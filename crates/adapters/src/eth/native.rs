use alloy_primitives::TxHash;
use std::str::FromStr;

use alloy_primitives::{B256, Bytes, U256, b256};
use application::eth::{
    logs::{APPROVAL_TOPIC, TRANSFER_TOPIC, is_native},
    methods::selector_of,
};
use domain::{
    chain::{AssetKind, Bucket, ChainAddress, ChainAsset, ChainFamily, LONGEST_TX_ID, TxRef},
    eth::{EthAddress, EthLog},
    native::{
        NativeAmount, NativeDetail, NativeKind, NativePlace, NativeTransaction, Origin, Outcome,
        Puzzle,
    },
};
use serde_json::Value;

pub mod evm;
pub mod tron;

const TRANSFER_SINGLE_TOPIC: B256 =
    b256!("0xc3d58168c5ae7397731d063d5bbf3d657854427343f4c083240f7aacaa2d0f62");
const TRANSFER_BATCH_TOPIC: B256 =
    b256!("0x4a39dc06d4c0dbc64b70af90fd698a233a518aa5d07e595d983b8c0526c8f7fb");
const ERROR_SELECTOR: [u8; 4] = [0x08, 0xc3, 0x79, 0xa0];
const PANIC_SELECTOR: [u8; 4] = [0x4e, 0x48, 0x7b, 0x71];
const WORD: usize = 32;
const LONGEST_TEXT: usize = 512;

pub struct RawParts<'a> {
    pub chain: u64,
    pub key: &'a str,
    pub place: NativePlace,
    pub tx: &'a Value,
    pub receipt: &'a Value,
    pub trace: &'a Value,
}

impl RawParts<'_> {
    fn start(&self, detail: NativeDetail) -> NativeTransaction {
        let named = hex::decode(self.key)
            .ok()
            .and_then(|id| TxRef::new(self.chain, &id));
        let readable = named.is_some();
        let kept = self.key.as_bytes();
        let shown = &kept[..kept.len().min(LONGEST_TX_ID)];
        let mut found = NativeTransaction::new(
            named
                .or_else(|| TxRef::new(self.chain, shown))
                .unwrap_or_else(|| TxRef::of_hash(self.chain, &TxHash::ZERO)),
            self.place.clone(),
            detail,
        );
        found.receipt_stored = self.receipt.is_object();
        if !readable {
            found.puzzle(
                Origin::transaction("tx"),
                Puzzle::Malformed("hash"),
                None,
                self.key.to_owned(),
            );
        }
        found
    }
}

#[derive(Clone, Copy)]
struct Reader {
    chain: u64,
    family: ChainFamily,
}

impl Reader {
    fn account(&self, value: &Value) -> Option<EthAddress> {
        self.family.parse(value.as_str()?).ok()
    }

    fn bucket(&self, address: &EthAddress) -> Bucket {
        Bucket::Account(ChainAddress::of_eth(self.chain, address))
    }

    fn party(&self, value: &Value) -> Option<Bucket> {
        self.account(value).map(|address| self.bucket(&address))
    }

    fn told_party(
        &self,
        found: &mut NativeTransaction,
        value: &Value,
        field: &'static str,
        origin: impl FnOnce() -> Origin,
    ) -> Option<Bucket> {
        let party = self.party(value);
        if party.is_none() && !value.is_null() {
            found.puzzle(origin(), Puzzle::Malformed(field), None, value.to_string());
        }
        party
    }

    fn asset(&self, kind: AssetKind) -> ChainAsset {
        ChainAsset {
            chain: self.chain,
            kind,
        }
    }

    fn coins(&self, amount: U256) -> NativeAmount {
        NativeAmount::of(self.asset(AssetKind::Native), amount)
    }

    fn issued(&self, id: String, amount: U256) -> NativeAmount {
        NativeAmount::of(self.asset(AssetKind::Issued(id)), amount)
    }

    fn logs(
        &self,
        found: &mut NativeTransaction,
        logs: &Value,
        path: &str,
        outcome: Outcome,
        detail: impl Fn(&Value, Option<B256>) -> NativeDetail,
    ) {
        let list = match logs {
            Value::Null => return,
            Value::Array(list) => list,
            other => {
                found.puzzle(
                    Origin::receipt(path),
                    Puzzle::Malformed("logs"),
                    None,
                    other.to_string(),
                );
                return;
            }
        };
        for (index, raw) in (0..).zip(list) {
            let origin = Origin::log(index, format!("{path}[{index}]"));
            let Some(log) = self.log(raw) else {
                let at = self.party(&raw["address"]);
                found.puzzle(origin, Puzzle::Malformed("log"), at, raw.to_string());
                continue;
            };
            match self.moves(&log) {
                Ok(moves) => {
                    for (kind, from, to, amount) in moves {
                        found.link(
                            origin.clone(),
                            kind,
                            (Some(from), Some(to)),
                            Some(amount),
                            outcome,
                            detail(raw, log.topics().first().copied()),
                        );
                    }
                }
                Err(puzzle) => found.puzzle(
                    origin,
                    puzzle,
                    Some(self.bucket(log.address())),
                    raw.to_string(),
                ),
            }
        }
    }

    fn log(&self, raw: &Value) -> Option<EthLog> {
        let topics = match &raw["topics"] {
            Value::Null => Vec::new(),
            topics => topics
                .as_array()?
                .iter()
                .map(|topic| B256::from_str(topic.as_str()?).ok())
                .collect::<Option<_>>()?,
        };
        let data = match &raw["data"] {
            Value::Null => Vec::new(),
            data => bytes(data)?,
        };
        Some(EthLog::new(
            self.account(&raw["address"])?,
            topics,
            Bytes::from(data),
        ))
    }

    fn moves(&self, log: &EthLog) -> Result<Vec<Move>, Puzzle> {
        let topics = log.topics();
        let party = |word: &B256| self.indexed(word).ok_or(Puzzle::Malformed("log"));
        let data: &[u8] = log.data();
        let token = || {
            self.asset(AssetKind::Token(ChainAddress::of_eth(
                self.chain,
                log.address(),
            )))
        };
        let kind = match topics.first() {
            Some(&TRANSFER_TOPIC) => NativeKind::Transfer,
            Some(&APPROVAL_TOPIC) => NativeKind::Approval,
            Some(&TRANSFER_SINGLE_TOPIC) => {
                let ([_, _, from, to], true) = (topics, data.len() == 2 * WORD) else {
                    return Err(Puzzle::Malformed("log"));
                };
                let (item, amount) = data.split_at(WORD);
                return Ok(vec![(
                    NativeKind::Transfer,
                    party(from)?,
                    party(to)?,
                    NativeAmount {
                        item: Some(U256::from_be_slice(item)),
                        ..NativeAmount::of(token(), U256::from_be_slice(amount))
                    },
                )]);
            }
            Some(&TRANSFER_BATCH_TOPIC) => {
                let ([_, _, from, to], Some((items, amounts))) = (topics, batch(data)) else {
                    return Err(Puzzle::Malformed("log"));
                };
                let (from, to) = (party(from)?, party(to)?);
                return Ok(items
                    .into_iter()
                    .zip(amounts)
                    .map(|(item, amount)| {
                        (
                            NativeKind::Transfer,
                            from.clone(),
                            to.clone(),
                            NativeAmount {
                                item: Some(item),
                                ..NativeAmount::of(token(), amount)
                            },
                        )
                    })
                    .collect());
            }
            _ => return Err(Puzzle::UnknownEvent),
        };
        let (from, to, amount) = match topics {
            [_, from, to] if data.len() == WORD => {
                let amount = U256::from_be_slice(data);
                let amount = if is_native(log) {
                    self.coins(amount)
                } else {
                    NativeAmount::of(token(), amount)
                };
                (from, to, amount)
            }
            [_, from, to, item] if data.is_empty() => (
                from,
                to,
                NativeAmount {
                    item: Some(U256::from_be_bytes(item.0)),
                    ..NativeAmount::of(token(), U256::from(1u8))
                },
            ),
            _ => return Err(Puzzle::Malformed("log")),
        };
        Ok(vec![(kind, party(from)?, party(to)?, amount)])
    }

    fn indexed(&self, word: &B256) -> Option<Bucket> {
        word[..12]
            .iter()
            .all(|byte| *byte == 0)
            .then(|| self.bucket(&EthAddress::from_word(*word)))
    }
}

type Move = (NativeKind, Bucket, Bucket, NativeAmount);

fn word_at(data: &[u8], start: usize) -> Option<U256> {
    data.get(start..start.checked_add(WORD)?)
        .map(U256::from_be_slice)
}

fn list_at(data: &[u8], head: usize) -> Option<Vec<U256>> {
    let start = usize::try_from(word_at(data, head)?).ok()?;
    let length = usize::try_from(word_at(data, start)?).ok()?;
    let from = start.checked_add(WORD)?;
    let to = from.checked_add(length.checked_mul(WORD)?)?;
    Some(
        data.get(from..to)?
            .as_chunks::<WORD>()
            .0
            .iter()
            .map(|word| U256::from_be_bytes(*word))
            .collect(),
    )
}

fn batch(data: &[u8]) -> Option<(Vec<U256>, Vec<U256>)> {
    let items = list_at(data, 0)?;
    let amounts = list_at(data, WORD)?;
    (items.len() == amounts.len() && !items.is_empty()).then_some((items, amounts))
}

fn bytes(value: &Value) -> Option<Vec<u8>> {
    let raw = value.as_str()?;
    hex::decode(raw.strip_prefix("0x").unwrap_or(raw)).ok()
}

fn selector(value: &Value) -> Option<[u8; 4]> {
    let raw = value.as_str()?;
    let head = raw.strip_prefix("0x").unwrap_or(raw).get(..8)?;
    selector_of(&hex::decode(head).ok()?)
}

fn quantity(value: &Value) -> Option<U256> {
    match value {
        Value::Number(number) => number.as_u64().map(U256::from),
        Value::String(raw) => match raw.strip_prefix("0x") {
            Some("") => None,
            Some(digits) => U256::from_str_radix(digits, 16).ok(),
            None if !raw.is_empty() && raw.bytes().all(|byte| byte.is_ascii_digit()) => {
                U256::from_str_radix(raw, 10).ok()
            }
            None => None,
        },
        _ => None,
    }
}

fn small(value: &Value) -> Option<u64> {
    u64::try_from(quantity(value)?).ok()
}

fn deceptive(letter: char) -> bool {
    letter.is_control()
        || matches!(
            letter,
            '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}'
        )
}

fn clean(text: &str) -> String {
    text.chars()
        .take(LONGEST_TEXT)
        .map(|letter| {
            if letter.is_whitespace() {
                ' '
            } else if deceptive(letter) {
                char::REPLACEMENT_CHARACTER
            } else {
                letter
            }
        })
        .collect()
}

fn revert_text(output: &[u8]) -> Option<String> {
    let selector = selector_of(output).filter(|selector| *selector != [0; 4])?;
    let body = output.get(4..)?;
    if selector == ERROR_SELECTOR {
        let start = usize::try_from(word_at(body, 0)?).ok()?;
        let length = usize::try_from(word_at(body, start)?).ok()?;
        let from = start.checked_add(WORD)?;
        let text = body.get(from..from.checked_add(length)?)?;
        return Some(clean(&String::from_utf8_lossy(text)));
    }
    if selector == PANIC_SELECTOR {
        return Some(format!("panic 0x{:x}", word_at(body, 0)?));
    }
    Some(format!("error 0x{}", hex::encode(selector)))
}

fn both(outer: Outcome, undone: bool) -> Outcome {
    if undone { Outcome::Undone } else { outer }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::keccak256;

    use super::*;

    #[test]
    fn batch_topics_are_the_hashes_of_their_signatures() {
        assert_eq!(
            TRANSFER_SINGLE_TOPIC,
            keccak256("TransferSingle(address,address,address,uint256,uint256)")
        );
        assert_eq!(
            TRANSFER_BATCH_TOPIC,
            keccak256("TransferBatch(address,address,address,uint256[],uint256[])")
        );
    }

    #[test]
    fn a_batch_with_wild_offsets_is_refused() {
        let word = |value: u64| U256::from(value).to_be_bytes::<32>().to_vec();
        let good = [word(64), word(128), word(1), word(7), word(1), word(9)].concat();
        assert_eq!(
            batch(&good),
            Some((vec![U256::from(7u8)], vec![U256::from(9u8)]))
        );
        let wild = [vec![0xff; 32], word(64)].concat();
        assert_eq!(batch(&wild), None);
        let endless = [word(64), word(64), vec![0xff; 32]].concat();
        assert_eq!(batch(&endless), None);
        assert_eq!(batch(&[]), None);
    }

    #[test]
    fn reasons_are_read_and_stripped_of_tricks() {
        let word = |value: u64| U256::from(value).to_be_bytes::<32>().to_vec();
        let mut text = "no\u{202e}\u{0}".as_bytes().to_vec();
        let length = text.len() as u64;
        text.resize(32, 0);
        let told = [ERROR_SELECTOR.to_vec(), word(32), word(length), text].concat();
        assert_eq!(revert_text(&told).as_deref(), Some("no\u{fffd}\u{fffd}"));
        let panic = [PANIC_SELECTOR.to_vec(), word(0x11)].concat();
        assert_eq!(revert_text(&panic).as_deref(), Some("panic 0x11"));
        assert_eq!(
            revert_text(&[1, 2, 3, 4]).as_deref(),
            Some("error 0x01020304")
        );
        let broken = [ERROR_SELECTOR.to_vec(), vec![0xff; 64]].concat();
        assert_eq!(revert_text(&broken), None);
        assert_eq!(revert_text(&[]), None);
    }

    #[test]
    fn quantities_come_as_hex_decimal_or_number() {
        assert_eq!(quantity(&"0x10".into()), Some(U256::from(16u8)));
        assert_eq!(quantity(&"10".into()), Some(U256::from(10u8)));
        assert_eq!(quantity(&10.into()), Some(U256::from(10u8)));
        for broken in ["", "0x", "0xzz", "-1", "1.5"] {
            assert_eq!(quantity(&broken.into()), None);
        }
        assert_eq!(quantity(&(-1).into()), None);
        assert_eq!(quantity(&format!("0x{}", "f".repeat(65)).into()), None);
    }
}

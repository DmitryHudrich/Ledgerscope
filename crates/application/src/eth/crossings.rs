use std::io;

use alloy_primitives::{B256, TxHash, U256, b256};

use domain::{
    chain::TRON_MAINNET as TRON,
    eth::{EthAddress, EthLog, EthReceipt},
};

const OFT_SENT: B256 = b256!("0x85496b760a4b7f8d66384b9df21b381f5d1b1e79f229a47aaf4c232edc2fe59a");
const OFT_RECEIVED: B256 =
    b256!("0xefed6d3500546b29533b128a29e3a94d70788727f0507505ac12eaf2e578fd9c");
const DLN_CREATED: B256 =
    b256!("0xfc8703fd57380f9dd234a89dce51333782d49c5902f307b02f03e014d18fe471");
const DLN_FULFILLED: B256 =
    b256!("0xd281ee92bab1446041582480d2c0a9dc91f855386bb27ea295faac1e992f7fe4");
const DLN_FULFILLED_EXACT: B256 =
    b256!("0xc164aca37b9805a1c9027b6f32260a069723a82926f6e9ece4926e4dd3ea8ecf");

const DLN_TRON: u64 = 100_000_026;
const DLN_SOLANA: u64 = 7_565_164;
const LONGEST_CROSSING_SECS: u64 = 6 * 3_600;
const CLOCK_SLACK_SECS: u64 = 120;

const ENDPOINTS: &[(u32, u64)] = &[
    (30_101, 1),
    (30_102, 56),
    (30_106, 43_114),
    (30_109, 137),
    (30_110, 42_161),
    (30_111, 10),
    (30_184, 8_453),
    (30_420, TRON),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CrossingProtocol {
    LayerZeroOft,
    DebridgeDln,
}

impl CrossingProtocol {
    pub fn as_str(self) -> &'static str {
        match self {
            CrossingProtocol::LayerZeroOft => "layerzero_oft",
            CrossingProtocol::DebridgeDln => "debridge_dln",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Side {
    Departure,
    Arrival,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Side::Departure => "departure",
            Side::Arrival => "arrival",
        }
    }

    fn other(self) -> Self {
        match self {
            Side::Departure => Side::Arrival,
            Side::Arrival => Side::Departure,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Peer {
    Chain(u64),
    Foreign(u64),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Crossing {
    pub protocol: CrossingProtocol,
    pub id: B256,
    pub side: Side,
    pub contract: EthAddress,
    pub peer: Option<Peer>,
    pub party: Option<EthAddress>,
    pub amount: Option<U256>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Hunt {
    pub protocol: CrossingProtocol,
    pub id: B256,
    pub side: Side,
    pub events: Vec<B256>,
    pub event_name: &'static str,
    pub indexed: bool,
    pub from: u64,
    pub to: u64,
}

impl Crossing {
    pub fn hunt(&self, at: u64) -> Hunt {
        let side = self.side.other();
        let (events, event_name) = match (self.protocol, side) {
            (CrossingProtocol::LayerZeroOft, Side::Departure) => (vec![OFT_SENT], "OFTSent"),
            (CrossingProtocol::LayerZeroOft, Side::Arrival) => (vec![OFT_RECEIVED], "OFTReceived"),
            (CrossingProtocol::DebridgeDln, Side::Departure) => (vec![DLN_CREATED], "CreatedOrder"),
            (CrossingProtocol::DebridgeDln, Side::Arrival) => {
                (vec![DLN_FULFILLED, DLN_FULFILLED_EXACT], "FulfilledOrder")
            }
        };
        let (from, to) = match side {
            Side::Arrival => (
                at.saturating_sub(CLOCK_SLACK_SECS),
                at.saturating_add(LONGEST_CROSSING_SECS),
            ),
            Side::Departure => (
                at.saturating_sub(LONGEST_CROSSING_SECS),
                at.saturating_add(CLOCK_SLACK_SECS),
            ),
        };
        Hunt {
            protocol: self.protocol,
            id: self.id,
            side,
            events,
            event_name,
            indexed: self.protocol == CrossingProtocol::LayerZeroOft,
            from,
            to,
        }
    }
}

#[async_trait::async_trait]
pub trait CrossingFinder: Send + Sync {
    async fn candidates(&self, hunt: &Hunt) -> Result<Vec<TxHash>, io::Error>;
}

fn word(data: &[u8], index: usize) -> Option<B256> {
    let start = index.checked_mul(32)?;
    data.get(start..start.checked_add(32)?)
        .map(B256::from_slice)
}

fn number(data: &[u8], index: usize) -> Option<U256> {
    word(data, index).map(|word| U256::from_be_bytes(word.0))
}

fn small(data: &[u8], index: usize) -> Option<u64> {
    number(data, index)?.try_into().ok()
}

fn endpoint(raw: u64) -> Peer {
    ENDPOINTS
        .iter()
        .find(|(known, _)| u64::from(*known) == raw)
        .map_or(Peer::Foreign(raw), |(_, chain)| Peer::Chain(*chain))
}

fn dln_chain(raw: u64) -> Peer {
    match raw {
        DLN_TRON => Peer::Chain(TRON),
        DLN_SOLANA => Peer::Foreign(raw),
        raw => Peer::Chain(raw),
    }
}

fn oft(log: &EthLog, side: Side) -> Option<Crossing> {
    let topics = log.topics();
    let data = log.data();
    if topics.len() != 3 {
        return None;
    }
    let amount = match side {
        Side::Departure => number(data, 2)?,
        Side::Arrival => number(data, 1)?,
    };
    Some(Crossing {
        protocol: CrossingProtocol::LayerZeroOft,
        id: topics[1],
        side,
        contract: *log.address(),
        peer: small(data, 0).map(endpoint),
        party: Some(EthAddress::from_word(topics[2])),
        amount: Some(amount),
    })
}

fn dln(log: &EthLog, side: Side) -> Option<Crossing> {
    let data = log.data();
    let id = word(data, 1)?;
    let order = usize::try_from(small(data, 0)?).ok()?;
    if order % 32 != 0 {
        return None;
    }
    let order = order / 32;
    let field = |index: usize| order.checked_add(index);
    let (peer, amount) = match side {
        Side::Departure => (small(data, field(5)?)?, number(data, field(4)?)?),
        Side::Arrival => (small(data, field(2)?)?, number(data, field(7)?)?),
    };
    let party = match side {
        Side::Departure => None,
        Side::Arrival => {
            let offset = usize::try_from(small(data, field(8)?)?).ok()?;
            let start = order.checked_mul(32)?.checked_add(offset)?;
            let length: usize = U256::from_be_slice(data.get(start..start.checked_add(32)?)?)
                .try_into()
                .ok()?;
            let from = start.checked_add(32)?;
            (length == 20)
                .then(|| data.get(from..from.checked_add(20)?))
                .flatten()
                .and_then(|raw| <[u8; 20]>::try_from(raw).ok())
                .map(EthAddress::from)
        }
    };
    Some(Crossing {
        protocol: CrossingProtocol::DebridgeDln,
        id,
        side,
        contract: *log.address(),
        peer: Some(dln_chain(peer)),
        party,
        amount: Some(amount),
    })
}

pub fn read(receipt: &EthReceipt) -> Vec<Crossing> {
    if !receipt.succeeded() {
        return Vec::new();
    }
    receipt
        .logs()
        .iter()
        .filter_map(|log| {
            let topic = *log.topics().first()?;
            match topic {
                OFT_SENT => oft(log, Side::Departure),
                OFT_RECEIVED => oft(log, Side::Arrival),
                DLN_CREATED => dln(log, Side::Departure),
                DLN_FULFILLED | DLN_FULFILLED_EXACT => dln(log, Side::Arrival),
                _ => None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use alloy_primitives::{Bytes, keccak256};

    use super::*;

    fn words(values: &[u64]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| U256::from(*value).to_be_bytes::<32>())
            .collect()
    }

    fn receipt(topics: Vec<B256>, data: Vec<u8>) -> EthReceipt {
        EthReceipt::new(
            true,
            None,
            vec![EthLog::new(
                EthAddress::from([0xcc; 20]),
                topics,
                Bytes::from(data),
            )],
        )
    }

    #[test]
    fn the_topics_match_their_signatures() {
        assert_eq!(
            keccak256("OFTSent(bytes32,uint32,address,uint256,uint256)"),
            OFT_SENT
        );
        assert_eq!(
            keccak256("OFTReceived(bytes32,uint32,address,uint256)"),
            OFT_RECEIVED
        );
        let order = "(uint64,bytes,uint256,bytes,uint256,uint256,bytes,uint256,bytes,bytes,bytes,bytes,bytes,bytes)";
        assert_eq!(
            keccak256(format!(
                "CreatedOrder({order},bytes32,bytes,uint256,uint256,uint32,bytes)"
            )),
            DLN_CREATED
        );
        assert_eq!(
            keccak256(format!("FulfilledOrder({order},bytes32,address,address)")),
            DLN_FULFILLED
        );
        assert_eq!(
            keccak256(format!(
                "FulfilledOrder({order},bytes32,uint256,address,address)"
            )),
            DLN_FULFILLED_EXACT
        );
    }

    #[test]
    fn a_layerzero_departure_looks_for_its_arrival() {
        let id = B256::repeat_byte(7);
        let party = EthAddress::from([0xaa; 20]);
        let found = read(&receipt(
            vec![OFT_SENT, id, B256::left_padding_from(&[0xaa; 20])],
            words(&[30_101, 100, 99]),
        ));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].peer, Some(Peer::Chain(1)));
        assert_eq!(found[0].party, Some(party));
        assert_eq!(found[0].amount, Some(U256::from(99)));

        let hunt = found[0].hunt(10_000);
        assert_eq!(
            (hunt.side, hunt.events),
            (Side::Arrival, vec![OFT_RECEIVED])
        );
        assert!(hunt.from < 10_000 && hunt.to > 10_000);
    }

    #[test]
    fn a_debridge_order_names_the_other_chain() {
        let mut data = words(&[96, 5, 0]);
        data.extend(words(&[1, 0, 1, 0, 500, DLN_TRON, 0, 400, 448]));
        data.extend(words(&[0, 0, 0, 0, 0]));
        data.extend(words(&[20]));
        data.extend([0xbb; 20]);
        data.extend([0; 12]);
        let sent = read(&receipt(vec![DLN_CREATED], data.clone()));
        assert_eq!(sent[0].peer, Some(Peer::Chain(TRON)));
        assert_eq!(sent[0].amount, Some(U256::from(500)));
        assert_eq!(sent[0].id, B256::from(U256::from(5)));

        let arrived = read(&receipt(vec![DLN_FULFILLED], data));
        assert_eq!(arrived[0].peer, Some(Peer::Chain(1)));
        assert_eq!(arrived[0].amount, Some(U256::from(400)));
        assert_eq!(arrived[0].party, Some(EthAddress::from([0xbb; 20])));
        assert_eq!(arrived[0].id, sent[0].id);
    }

    #[test]
    fn broken_logs_are_skipped() {
        assert!(read(&receipt(vec![DLN_CREATED], vec![0xff; 70])).is_empty());
        assert!(read(&receipt(vec![DLN_FULFILLED], vec![0xff; 640])).is_empty());
        assert!(read(&receipt(vec![OFT_SENT], words(&[1]))).is_empty());
    }
}

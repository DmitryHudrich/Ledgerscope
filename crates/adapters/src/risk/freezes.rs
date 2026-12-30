use std::{collections::HashMap, io, sync::Arc};

use alloy_primitives::{B256, keccak256};
use application::{
    eth::ports::{EthRpcSource, LogQuery},
    risk::{FreezeEvent, FreezePage, FreezeSource},
};
use domain::eth::EthAddress;
use serde_json::Value;
use time::OffsetDateTime;

use crate::eth::{TronGridScreener, tron::TRON_MAINNET};

const USDT: &str = "usdt_blacklist";
const USDC: &str = "usdc_blacklist";
const TRON_USDT: &str = "TR7NHqjeKQxGTCi8q8ZY4pL8otSzgjLj6t";
const PAGE: usize = 200;
const ETHEREUM: u64 = 1;
const ETHEREUM_USDT: &str = "0xdac17f958d2ee523a2206206994597c13d831ec7";
const ETHEREUM_USDC: &str = "0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48";
const FIRST_BLOCK: u64 = 4_634_748;
const WINDOW: u64 = 5_000;
const CONFIRMATIONS: u64 = 64;

fn title(list: &str) -> &'static str {
    if list == USDC {
        "Frozen by Circle (USDC)"
    } else {
        "Frozen by Tether (USDT)"
    }
}

pub struct TronFreezes {
    grid: TronGridScreener,
}

impl TronFreezes {
    pub fn new(grid: TronGridScreener) -> Self {
        Self { grid }
    }

    async fn stream(&self, name: &str, since: u64) -> Result<Vec<Value>, io::Error> {
        self.grid
            .contract_events(TRON_USDT, Some(name), since, None, PAGE)
            .await
            .map_err(|error| io::Error::other(error.to_string()))
    }
}

fn tron_event(item: &Value, frozen: bool) -> Option<(u64, FreezeEvent)> {
    let at = item["block_timestamp"].as_u64()?;
    let result = &item["result"];
    let raw = result["_user"].as_str().or_else(|| result["0"].as_str())?;
    let tx = item["transaction_id"].as_str().unwrap_or_default();
    let block = item["block_number"].as_u64().unwrap_or_default();
    Some((
        at,
        FreezeEvent {
            list: USDT.to_owned(),
            chain_id: TRON_MAINNET,
            address: EthAddress::parse_any(raw).ok()?,
            frozen,
            at: OffsetDateTime::from_unix_timestamp_nanos(i128::from(at) * 1_000_000).ok()?,
            name: title(USDT).to_owned(),
            evidence: format!("blacklist event in transaction {tx}, block {block}"),
        },
    ))
}

fn merge(added: Vec<Value>, removed: Vec<Value>, since: u64) -> FreezePage {
    let last = |items: &[Value]| {
        items
            .iter()
            .filter_map(|item| item["block_timestamp"].as_u64())
            .max()
    };
    let horizon = [&added, &removed]
        .into_iter()
        .filter(|items| items.len() >= PAGE)
        .filter_map(|items| last(items))
        .min();
    let newest = last(&added).max(last(&removed)).unwrap_or(since);
    let events = added
        .iter()
        .filter_map(|item| tron_event(item, true))
        .chain(removed.iter().filter_map(|item| tron_event(item, false)))
        .filter(|(at, _)| horizon.is_none_or(|horizon| *at <= horizon))
        .map(|(_, event)| event)
        .collect();
    let next = match horizon {
        Some(horizon) if horizon <= since => since.saturating_add(1),
        Some(horizon) => horizon,
        None => newest.max(since),
    };
    FreezePage {
        events,
        cursor: next.to_string(),
        more: horizon.is_some(),
    }
}

#[async_trait::async_trait]
impl FreezeSource for TronFreezes {
    fn name(&self) -> &str {
        "usdt_blacklist_tron"
    }

    async fn page(&self, cursor: &str) -> Result<FreezePage, io::Error> {
        let since = cursor.parse::<u64>().unwrap_or(0);
        let added = self.stream("AddedBlackList", since).await?;
        let removed = self.stream("RemovedBlackList", since).await?;
        Ok(merge(added, removed, since))
    }
}

pub struct EvmFreezes {
    rpc: Arc<dyn EthRpcSource>,
    contracts: HashMap<EthAddress, &'static str>,
    topics: HashMap<B256, bool>,
}

impl EvmFreezes {
    pub fn on(chain_id: u64, rpc: Arc<dyn EthRpcSource>) -> Option<Self> {
        if chain_id != ETHEREUM {
            return None;
        }
        let contracts = [(ETHEREUM_USDT, USDT), (ETHEREUM_USDC, USDC)]
            .into_iter()
            .filter_map(|(raw, list)| Some((raw.parse().ok()?, list)))
            .collect();
        let topics = [
            ("AddedBlackList(address)", true),
            ("RemovedBlackList(address)", false),
            ("Blacklisted(address)", true),
            ("UnBlacklisted(address)", false),
        ]
        .into_iter()
        .map(|(signature, frozen)| (keccak256(signature), frozen))
        .collect();
        Some(Self {
            rpc,
            contracts,
            topics,
        })
    }
}

#[async_trait::async_trait]
impl FreezeSource for EvmFreezes {
    fn name(&self) -> &str {
        "issuer_blacklists_ethereum"
    }

    async fn page(&self, cursor: &str) -> Result<FreezePage, io::Error> {
        let from = cursor.parse::<u64>().unwrap_or(FIRST_BLOCK);
        let head = self.rpc.head_block().await?.saturating_sub(CONFIRMATIONS);
        if from > head {
            return Ok(FreezePage {
                events: Vec::new(),
                cursor: from.to_string(),
                more: false,
            });
        }
        let to = from.saturating_add(WINDOW - 1).min(head);
        let query = LogQuery {
            addresses: self.contracts.keys().copied().collect(),
            events: self.topics.keys().copied().collect(),
            topics: [None; 3],
            from_block: from,
            to_block: to,
        };
        let logs = self
            .rpc
            .logs(&query)
            .await?
            .ok_or_else(|| io::Error::other("the node serves no logs"))?;
        let mut times: HashMap<u64, u64> = HashMap::new();
        let mut events = Vec::new();
        for found in logs {
            let log = &found.log;
            let Some(list) = self.contracts.get(log.address()) else {
                continue;
            };
            let topics = log.topics();
            let Some(frozen) = topics.first().and_then(|topic| self.topics.get(topic)) else {
                continue;
            };
            let word = match topics.get(1) {
                Some(word) => *word,
                None if log.data().len() == 32 => B256::from_slice(log.data()),
                None => continue,
            };
            let at = match times.get(&found.block) {
                Some(at) => *at,
                None => {
                    let at = self
                        .rpc
                        .block_time(found.block)
                        .await?
                        .ok_or_else(|| io::Error::other("the node named no block time"))?;
                    times.insert(found.block, at);
                    at
                }
            };
            let Some(at) = i64::try_from(at)
                .ok()
                .and_then(|at| OffsetDateTime::from_unix_timestamp(at).ok())
            else {
                continue;
            };
            events.push(FreezeEvent {
                list: (*list).to_owned(),
                chain_id: ETHEREUM,
                address: EthAddress::from_word(word),
                frozen: *frozen,
                at,
                name: title(list).to_owned(),
                evidence: format!(
                    "blacklist event in transaction {}, block {}",
                    found.tx_hash, found.block
                ),
            });
        }
        Ok(FreezePage {
            events,
            cursor: to.saturating_add(1).to_string(),
            more: to < head,
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn item(at: u64, byte: u8) -> Value {
        json!({
            "block_timestamp": at,
            "block_number": 1,
            "transaction_id": "aa",
            "result": { "_user": format!("0x{}", hex::encode([byte; 20])) },
        })
    }

    #[test]
    fn a_full_stream_holds_the_other_one_back() {
        let added: Vec<Value> = (0..PAGE as u64).map(|at| item(1_000 + at, 1)).collect();
        let page = merge(added, vec![item(1_050, 2), item(9_000, 3)], 0);
        assert!(page.more);
        assert_eq!(page.cursor, "1199");
        assert_eq!(page.events.iter().filter(|event| !event.frozen).count(), 1);
    }

    #[test]
    fn a_quiet_stream_ends_the_reading() {
        let page = merge(vec![item(500, 1)], Vec::new(), 100);
        assert!(!page.more);
        assert_eq!(page.cursor, "500");
        assert_eq!(page.events.len(), 1);
        assert_eq!(merge(Vec::new(), Vec::new(), 100).cursor, "100");
    }

    #[test]
    fn a_broken_item_is_skipped() {
        let page = merge(vec![json!({ "result": 1 }), item(500, 1)], Vec::new(), 0);
        assert_eq!(page.events.len(), 1);
    }
}

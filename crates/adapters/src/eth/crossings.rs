use std::{io, sync::Arc};

use alloy_primitives::{B256, TxHash};
use application::eth::{
    crossings::{CrossingFinder, CrossingProtocol, Hunt, Side},
    ports::{EthRpcSource, LogQuery},
};
use domain::eth::EthAddress;

use crate::eth::TronGridScreener;

const WINDOW: u64 = 4_000;
const MAX_WINDOWS: usize = 60;
const MAX_CANDIDATES: usize = 60;
const TRON_PAGES: usize = 10;
const TRON_PAGE: usize = 200;
const DLN_SOURCE: &str = "0xef4fb24ad0916217251f553c0596f8edc630eb66";
const DLN_DESTINATION: &str = "0xe7351fd770a37282b91d153ee690b63579d6dd7f";
const TRON_OFT: &str = "TFG4wBaDQ8sHWWP1ACeSGnoNR6RRzevLPt";
const TRON_DLN_SOURCE: &str = "TX2Ut1reF59i2WPzsYVoMfA25EkUkavnd5";
const TRON_DLN_DESTINATION: &str = "TXCbCdoHjg28g36X5jnWTP88mRzx54RqXp";

pub struct EvmCrossings {
    rpc: Arc<dyn EthRpcSource>,
}

impl EvmCrossings {
    pub fn new(rpc: Arc<dyn EthRpcSource>) -> Self {
        Self { rpc }
    }

    async fn first_block_at(&self, at: u64, head: u64) -> Result<u64, io::Error> {
        let (mut low, mut high) = (1u64, head);
        while low < high {
            let middle = low + (high - low) / 2;
            let time = self
                .rpc
                .block_time(middle)
                .await?
                .ok_or_else(|| io::Error::other("the node named no block time"))?;
            if time < at {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        Ok(low)
    }
}

#[async_trait::async_trait]
impl CrossingFinder for EvmCrossings {
    async fn candidates(&self, hunt: &Hunt) -> Result<Vec<TxHash>, io::Error> {
        let head = self.rpc.head_block().await?;
        let first = self.first_block_at(hunt.from, head).await?;
        let last = self.first_block_at(hunt.to, head).await?;
        let addresses: Vec<EthAddress> = match (hunt.protocol, hunt.side) {
            (CrossingProtocol::LayerZeroOft, _) => Vec::new(),
            (CrossingProtocol::DebridgeDln, Side::Departure) => vec![DLN_SOURCE],
            (CrossingProtocol::DebridgeDln, Side::Arrival) => vec![DLN_DESTINATION],
        }
        .into_iter()
        .filter_map(|raw| raw.parse().ok())
        .collect();

        let mut windows = Vec::new();
        let mut from = first;
        while from <= last {
            let to = from.saturating_add(WINDOW - 1).min(last);
            windows.push((from, to));
            from = to.saturating_add(1);
        }
        if hunt.side == Side::Departure {
            windows.reverse();
        }
        for (from_block, to_block) in windows.into_iter().take(MAX_WINDOWS) {
            let logs = self
                .rpc
                .logs(&LogQuery {
                    addresses: addresses.clone(),
                    events: hunt.events.clone(),
                    topic: hunt.indexed.then_some(hunt.id),
                    from_block,
                    to_block,
                })
                .await?
                .ok_or_else(|| io::Error::other("the node serves no logs"))?;
            let found: Vec<TxHash> = logs
                .iter()
                .filter(|found| {
                    hunt.indexed || found.log.data().get(32..64) == Some(hunt.id.as_slice())
                })
                .map(|found| found.tx_hash)
                .collect();
            if !found.is_empty() {
                return Ok(found);
            }
        }
        Ok(Vec::new())
    }
}

pub struct TronCrossings {
    grid: TronGridScreener,
}

impl TronCrossings {
    pub fn new(grid: TronGridScreener) -> Self {
        Self { grid }
    }
}

fn names(item: &serde_json::Value, id: &B256) -> Option<bool> {
    let guid = item["result"]["guid"]
        .as_str()
        .or_else(|| item["result"]["0"].as_str())?;
    Some(
        guid.trim_start_matches("0x")
            .eq_ignore_ascii_case(&hex::encode(id)),
    )
}

#[async_trait::async_trait]
impl CrossingFinder for TronCrossings {
    async fn candidates(&self, hunt: &Hunt) -> Result<Vec<TxHash>, io::Error> {
        let (contract, event) = match (hunt.protocol, hunt.side) {
            (CrossingProtocol::LayerZeroOft, _) => (TRON_OFT, Some(hunt.event_name)),
            (CrossingProtocol::DebridgeDln, Side::Departure) => (TRON_DLN_SOURCE, None),
            (CrossingProtocol::DebridgeDln, Side::Arrival) => (TRON_DLN_DESTINATION, None),
        };
        let until = hunt.to.saturating_mul(1_000);
        let mut since = hunt.from.saturating_mul(1_000);
        let mut unknown: Vec<TxHash> = Vec::new();
        for _ in 0..TRON_PAGES {
            let page = self
                .grid
                .contract_events(contract, event, since, Some(until), TRON_PAGE)
                .await
                .map_err(|error| io::Error::other(error.to_string()))?;
            for item in &page {
                let Some(hash) = item["transaction_id"]
                    .as_str()
                    .and_then(|raw| raw.parse::<TxHash>().ok())
                else {
                    continue;
                };
                match names(item, &hunt.id) {
                    Some(true) => return Ok(vec![hash]),
                    Some(false) => {}
                    None if !unknown.contains(&hash) => unknown.push(hash),
                    None => {}
                }
            }
            let newest = page
                .iter()
                .filter_map(|item| item["block_timestamp"].as_u64())
                .max();
            match newest {
                Some(newest) if page.len() >= TRON_PAGE && unknown.len() < MAX_CANDIDATES => {
                    since = newest.max(since.saturating_add(1));
                }
                _ => break,
            }
        }
        if hunt.side == Side::Departure {
            unknown.reverse();
        }
        unknown.truncate(MAX_CANDIDATES);
        Ok(unknown)
    }
}

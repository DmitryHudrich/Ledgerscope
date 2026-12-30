use std::{io, sync::Arc, time::Duration};

use alloy_primitives::TxHash;
use application::{
    crossings::{CrossingFinder, Hunt, Side, blocks_between},
    eth::ports::{EthRpcSource, EthTxSource, LogQuery},
};
use futures::StreamExt;

const FIRST_WINDOW: u64 = 250;
const WIDEST_WINDOW: u64 = 2_000;
const NARROWEST_WINDOW: u64 = 40;
const MAX_QUESTIONS: usize = 40;
const LONGEST_ANSWER: Duration = Duration::from_secs(30);

pub struct LogCrossings {
    rpc: Arc<dyn EthRpcSource>,
}

impl LogCrossings {
    pub fn new(rpc: Arc<dyn EthRpcSource>) -> Self {
        Self { rpc }
    }
}

#[async_trait::async_trait]
impl CrossingFinder for LogCrossings {
    async fn candidates(&self, hunt: &Hunt) -> Result<Vec<TxHash>, io::Error> {
        let span = blocks_between(self.rpc.as_ref(), hunt.from, hunt.to).await?;
        let mut left = Some((span.from_block(), span.to_block()));
        let mut width = FIRST_WINDOW;
        for _ in 0..MAX_QUESTIONS {
            let Some(whole) = left else {
                return Ok(Vec::new());
            };
            let ((from_block, to_block), rest) = cut(whole, width, hunt.side);
            let query = LogQuery {
                addresses: hunt.contracts.clone(),
                events: hunt.events.clone(),
                topics: hunt.topics,
                from_block,
                to_block,
            };
            let answer = tokio::time::timeout(LONGEST_ANSWER, self.rpc.logs(&query))
                .await
                .unwrap_or_else(|_| Err(io::Error::other("the node did not answer in time")));
            let logs = match answer {
                Ok(Some(logs)) => logs,
                Ok(None) => return Err(io::Error::other("the node serves no logs")),
                Err(_) if width > NARROWEST_WINDOW => {
                    width = (width / 2).max(NARROWEST_WINDOW);
                    continue;
                }
                Err(error) => return Err(error),
            };
            let mut found: Vec<TxHash> = logs
                .iter()
                .filter(|found| hunt.fits(&found.log))
                .map(|found| found.tx_hash)
                .collect();
            found.dedup();
            if !found.is_empty() {
                return Ok(found);
            }
            left = rest;
            width = (width * 2).min(WIDEST_WINDOW);
        }
        Err(io::Error::other(
            "the nodes take too narrow windows to look the whole time through",
        ))
    }
}

type Window = (u64, u64);

fn cut((from, to): Window, width: u64, side: Side) -> (Window, Option<Window>) {
    match side {
        Side::Arrival => {
            let end = from.saturating_add(width - 1).min(to);
            ((from, end), (end < to).then(|| (end + 1, to)))
        }
        Side::Departure => {
            let start = to.saturating_sub(width - 1).max(from);
            ((start, to), (start > from).then(|| (from, start - 1)))
        }
    }
}

pub struct DatasetCrossings {
    dataset: Arc<dyn EthTxSource>,
    rpc: Arc<dyn EthRpcSource>,
}

impl DatasetCrossings {
    pub fn new(dataset: Arc<dyn EthTxSource>, rpc: Arc<dyn EthRpcSource>) -> Self {
        Self { dataset, rpc }
    }
}

#[async_trait::async_trait]
impl CrossingFinder for DatasetCrossings {
    async fn candidates(&self, hunt: &Hunt) -> Result<Vec<TxHash>, io::Error> {
        let span = blocks_between(self.rpc.as_ref(), hunt.from, hunt.to).await?;
        let last = match self.dataset.available_until().await {
            Some(until) if until >= span.from_block() => until.min(span.to_block()),
            _ => {
                return Err(io::Error::other(
                    "the public dataset does not reach these blocks yet",
                ));
            }
        };
        let mut txs = self.dataset.txs(span.from_block(), last).await;
        let mut found = Vec::new();
        while let Some(mined) = txs.next().await {
            let mined = mined?;
            if mined.receipt().logs().iter().any(|log| hunt.fits(log)) {
                found.push(*mined.tx().tx_hash());
            }
        }
        if found.is_empty() && last < span.to_block() {
            return Err(io::Error::other(
                "the public dataset ends before the window of this crossing",
            ));
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_starts_next_to_the_known_side() {
        assert_eq!(
            cut((1, 900), 250, Side::Arrival),
            ((1, 250), Some((251, 900)))
        );
        assert_eq!(
            cut((1, 900), 250, Side::Departure),
            ((651, 900), Some((1, 650)))
        );
        assert_eq!(cut((5, 5), 250, Side::Arrival), ((5, 5), None));
        assert_eq!(cut((5, 9), 250, Side::Departure), ((5, 9), None));
    }
}

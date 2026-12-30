use std::{io, sync::Arc};

use alloy_primitives::TxHash;
use application::{
    crossings::{CrossingFinder, Hunt, Side, blocks_between},
    eth::ports::{EthRpcSource, EthTxSource, LogQuery},
};
use futures::StreamExt;

const WINDOW: u64 = 4_000;
const MAX_WINDOWS: usize = 60;

pub struct LogCrossings {
    rpc: Arc<dyn EthRpcSource>,
}

impl LogCrossings {
    pub fn new(rpc: Arc<dyn EthRpcSource>) -> Self {
        Self { rpc }
    }
}

fn windows(first: u64, last: u64, side: Side) -> Vec<(u64, u64)> {
    let mut windows = Vec::new();
    let mut from = first;
    while from <= last {
        let to = from.saturating_add(WINDOW - 1).min(last);
        windows.push((from, to));
        from = to.saturating_add(1);
    }
    if side == Side::Departure {
        windows.reverse();
    }
    windows
}

#[async_trait::async_trait]
impl CrossingFinder for LogCrossings {
    async fn candidates(&self, hunt: &Hunt) -> Result<Vec<TxHash>, io::Error> {
        let span = blocks_between(self.rpc.as_ref(), hunt.from, hunt.to).await?;
        for (from_block, to_block) in windows(span.from_block(), span.to_block(), hunt.side)
            .into_iter()
            .take(MAX_WINDOWS)
        {
            let logs = self
                .rpc
                .logs(&LogQuery {
                    addresses: hunt.contracts.clone(),
                    events: hunt.events.clone(),
                    topics: hunt.topics,
                    from_block,
                    to_block,
                })
                .await?
                .ok_or_else(|| io::Error::other("the node serves no logs"))?;
            let mut found: Vec<TxHash> = logs
                .iter()
                .filter(|found| hunt.fits(&found.log))
                .map(|found| found.tx_hash)
                .collect();
            found.dedup();
            if !found.is_empty() {
                return Ok(found);
            }
        }
        Ok(Vec::new())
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
    fn a_departure_is_sought_from_the_newest_blocks() {
        assert_eq!(windows(1, 9_000, Side::Arrival).first(), Some(&(1, 4_000)));
        assert_eq!(
            windows(1, 9_000, Side::Departure).first(),
            Some(&(8_001, 9_000))
        );
        assert_eq!(windows(5, 5, Side::Arrival), vec![(5, 5)]);
    }
}

use std::{
    collections::{HashMap, HashSet},
    io,
    sync::Arc,
};

use alloy_primitives::TxHash;
use futures::StreamExt;
use tokio::sync::Mutex;

use domain::eth::{BlockRange, EthAddress, MinedTx};

use super::blocks_between;
use crate::eth::ports::{AddressHistory, AddressScreener, EthRpcSource, EthTxIndex, HistoryPage};

const TXS_AT_ONCE: usize = 6;
const EVENTS_PER_TX: usize = 2;

pub struct PeerHistory {
    index: Option<Arc<dyn EthTxIndex>>,
    screener: Option<Arc<dyn AddressScreener>>,
    rpc: Arc<dyn EthRpcSource>,
    windows: Mutex<HashMap<(u64, u64), Option<BlockRange>>>,
}

impl PeerHistory {
    pub fn new(
        index: Option<Arc<dyn EthTxIndex>>,
        screener: Option<Arc<dyn AddressScreener>>,
        rpc: Arc<dyn EthRpcSource>,
    ) -> Self {
        Self {
            index,
            screener,
            rpc,
            windows: Mutex::new(HashMap::new()),
        }
    }

    async fn indexed(&self, index: &dyn EthTxIndex, from: u64, to: u64) -> Option<BlockRange> {
        let mut windows = self.windows.lock().await;
        if let Some(known) = windows.get(&(from, to)) {
            return *known;
        }
        let covered = async {
            let span = blocks_between(self.rpc.as_ref(), from, to).await?;
            let coverage = index.coverage(span).await?;
            Ok::<_, io::Error>(
                coverage
                    .ranges()
                    .iter()
                    .any(|known| {
                        known.from_block() <= span.from_block()
                            && known.to_block() >= span.to_block()
                    })
                    .then_some(span),
            )
        }
        .await
        .unwrap_or_else(|error| {
            tracing::debug!("the index was not asked for a peer window: {error}");
            None
        });
        windows.insert((from, to), covered);
        covered
    }

    async fn screened(
        &self,
        screener: &dyn AddressScreener,
        address: &EthAddress,
        from: u64,
        to: u64,
        limit: usize,
    ) -> Result<HistoryPage, io::Error> {
        let until = to.saturating_add(1).saturating_mul(1_000);
        let found = screener
            .activity(address, Some(until), limit.saturating_mul(EVENTS_PER_TX))
            .await
            .map_err(|error| io::Error::other(error.to_string()))?;
        let reached = found.cutoff_ms.is_none_or(|cutoff| cutoff / 1_000 < from);
        let mut seen: HashSet<TxHash> = HashSet::new();
        let mut hashes: Vec<TxHash> = found
            .events
            .iter()
            .filter(|event| (from..=to).contains(&(event.timestamp_ms / 1_000)))
            .map(|event| event.tx_hash)
            .filter(|hash| seen.insert(*hash))
            .collect();
        let mut complete = reached && hashes.len() <= limit;
        hashes.truncate(limit);

        let mut answers = futures::stream::iter(hashes)
            .map(|hash| async move { self.rpc.mined(&hash).await })
            .buffered(TXS_AT_ONCE);
        let mut txs: Vec<MinedTx> = Vec::new();
        while let Some(answer) = answers.next().await {
            match answer {
                Ok(Some(mined)) => txs.push(mined),
                Ok(None) => complete = false,
                Err(error) => {
                    tracing::debug!("a transaction of a peer history was not read: {error}");
                    complete = false;
                }
            }
        }
        Ok(HistoryPage { txs, complete })
    }
}

#[async_trait::async_trait]
impl AddressHistory for PeerHistory {
    async fn txs(
        &self,
        address: &EthAddress,
        from_time: u64,
        to_time: u64,
        limit: usize,
    ) -> Result<HistoryPage, io::Error> {
        if let Some(index) = &self.index
            && let Some(span) = self.indexed(index.as_ref(), from_time, to_time).await
        {
            let mut txs = index
                .txs_touching(&[*address], span, limit.saturating_add(1))
                .await?;
            let complete = txs.len() <= limit;
            txs.truncate(limit);
            return Ok(HistoryPage { txs, complete });
        }
        match &self.screener {
            Some(screener) => {
                self.screened(screener.as_ref(), address, from_time, to_time, limit)
                    .await
            }
            None => Err(io::Error::other(
                "neither an index nor an address history covers this window",
            )),
        }
    }
}

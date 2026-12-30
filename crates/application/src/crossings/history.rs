use std::{
    collections::{HashMap, HashSet},
    io,
    sync::Arc,
    time::{Duration, Instant},
};

use alloy_primitives::TxHash;
use futures::StreamExt;
use tokio::sync::Mutex;

use domain::eth::{BlockRange, EthAddress, MinedTx};

use super::{blocks_between, memory::settled};
use crate::eth::ports::{AddressHistory, AddressScreener, EthRpcSource, EthTxIndex, HistoryPage};

const TXS_AT_ONCE: usize = 6;
const EVENTS_PER_TX: usize = 2;
const MOST_TXS: usize = 10_000;
const MOST_LISTS: usize = 5_000;
const UNCOVERED_FOR: Duration = Duration::from_secs(60);

type Coverage = (Instant, Option<BlockRange>);

pub struct PeerHistory {
    index: Option<Arc<dyn EthTxIndex>>,
    screener: Option<Arc<dyn AddressScreener>>,
    rpc: Arc<dyn EthRpcSource>,
    windows: Mutex<HashMap<(u64, u64), Coverage>>,
    listed: Mutex<HashMap<(EthAddress, u64, u64), Listed>>,
    mined: Mutex<HashMap<TxHash, MinedTx>>,
}

#[derive(Clone)]
struct Listed {
    hashes: Vec<TxHash>,
    complete: bool,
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
            listed: Mutex::new(HashMap::new()),
            mined: Mutex::new(HashMap::new()),
        }
    }

    async fn indexed(&self, index: &dyn EthTxIndex, from: u64, to: u64) -> Option<BlockRange> {
        let mut windows = self.windows.lock().await;
        if let Some((at, known)) = windows.get(&(from, to))
            && (known.is_some() || at.elapsed() < UNCOVERED_FOR)
        {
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
        windows.insert((from, to), (Instant::now(), covered));
        covered
    }

    async fn list(
        &self,
        screener: &dyn AddressScreener,
        address: &EthAddress,
        from: u64,
        to: u64,
        limit: usize,
    ) -> Result<Listed, io::Error> {
        let key = (*address, from, to);
        if let Some(known) = self.listed.lock().await.get(&key) {
            return Ok(known.clone());
        }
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
        let complete = reached && hashes.len() <= limit;
        hashes.truncate(limit);
        let found = Listed { hashes, complete };
        if settled(to) {
            let mut listed = self.listed.lock().await;
            if listed.len() >= MOST_LISTS {
                listed.clear();
            }
            listed.insert(key, found.clone());
        }
        Ok(found)
    }

    async fn screened(
        &self,
        screener: &dyn AddressScreener,
        address: &EthAddress,
        from: u64,
        to: u64,
        limit: usize,
    ) -> Result<HistoryPage, io::Error> {
        let Listed {
            hashes,
            mut complete,
        } = self.list(screener, address, from, to, limit).await?;
        let mut txs: Vec<MinedTx> = Vec::with_capacity(hashes.len());
        let mut wanted = Vec::new();
        {
            let mined = self.mined.lock().await;
            for hash in hashes {
                match mined.get(&hash) {
                    Some(known) => txs.push(known.clone()),
                    None => wanted.push(hash),
                }
            }
        }

        let mut answers = futures::stream::iter(wanted)
            .map(|hash| async move { self.rpc.mined(&hash).await })
            .buffer_unordered(TXS_AT_ONCE);
        let mut fresh: Vec<MinedTx> = Vec::new();
        while let Some(answer) = answers.next().await {
            match answer {
                Ok(Some(mined)) => fresh.push(mined),
                Ok(None) => complete = false,
                Err(error) => {
                    tracing::debug!("a transaction of a peer history was not read: {error}");
                    complete = false;
                }
            }
        }
        let mut mined = self.mined.lock().await;
        if mined.len().saturating_add(fresh.len()) > MOST_TXS {
            mined.clear();
        }
        mined.extend(
            fresh
                .iter()
                .filter(|found| settled(found.tx().timestamp()))
                .map(|found| (*found.tx().tx_hash(), found.clone())),
        );
        txs.extend(fresh);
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

use std::{
    collections::{HashMap, HashSet},
    io,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use application::native::{NativeQuery, NativeStock, NativeTxSource};
use domain::{
    eth::EthAddress,
    native::{NativePlace, NativeTransaction},
};
use serde_json::Value;
use tokio::sync::Notify;

use crate::eth::{
    ClickhouseTxRepository,
    native::{self, RawParts},
};

const WINDOW: u64 = 20;
const GIVE_UP_AFTER: usize = 5;
const PAUSES: [Duration; 3] = [
    Duration::from_millis(500),
    Duration::from_secs(3),
    Duration::from_secs(10),
];
const PROBLEM_CHARS: usize = 300;

#[derive(Clone, Debug, PartialEq)]
pub struct RawTx {
    pub tx_hash: String,
    pub index: u32,
    pub tx: Value,
    pub receipt: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RawBlock {
    pub number: u64,
    pub header: Value,
    pub txs: Vec<RawTx>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RawTransaction {
    pub block_number: u64,
    pub tx_index: u32,
    pub timestamp: u64,
    pub header: Value,
    pub tx: Value,
    pub receipt: Value,
    pub trace: Value,
}

#[derive(Clone, Debug, Default)]
pub struct RawFilter {
    pub from_block: Option<u64>,
    pub to_block: Option<u64>,
    pub address: Option<String>,
    pub hashes: Option<Vec<String>>,
    pub limit: u32,
    pub offset: u64,
}

#[derive(Clone, Debug)]
pub struct RawRow {
    pub block_number: u64,
    pub tx_index: u32,
    pub tx_hash: String,
    pub timestamp: u64,
    pub tx: Value,
    pub receipt: Value,
}

#[derive(Clone, Debug, Default)]
pub struct RawPage {
    pub total: u64,
    pub stored_blocks: u64,
    pub rows: Vec<RawRow>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoredRanges {
    pub indexed: Vec<(u64, u64)>,
    pub raw: Vec<(u64, u64)>,
    pub traces: Vec<(u64, u64)>,
}

#[async_trait::async_trait]
pub trait RawSource: Send + Sync {
    async fn raw_blocks(&self, from: u64, to: u64) -> io::Result<Vec<RawBlock>>;

    fn window(&self) -> u64 {
        WINDOW
    }

    fn traces_apart(&self) -> bool {
        false
    }

    async fn traces(&self, _from: u64, _to: u64) -> io::Result<Vec<(u64, Value)>> {
        Ok(Vec::new())
    }

    fn spelled(&self, address: &EthAddress) -> String {
        address.hex()
    }

    fn native(&self, parts: &RawParts<'_>) -> NativeTransaction {
        native::evm::read(parts)
    }
}

pub fn tx_key(hash: &str) -> String {
    hash.trim().trim_start_matches("0x").to_ascii_lowercase()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BackfillStatus {
    pub running: bool,
    pub from_block: u64,
    pub to_block: u64,
    pub done: u64,
    pub total: u64,
    pub failed: u64,
    pub traces: bool,
    pub note: Option<String>,
    pub problem: Option<String>,
}

pub struct RawArchive {
    source: Arc<dyn RawSource>,
    dataset: Option<Arc<dyn RawSource>>,
    store: ClickhouseTxRepository,
    status: Mutex<BackfillStatus>,
    cancelled: AtomicBool,
    halt: Notify,
}

fn scrubbed(message: &str) -> String {
    let words: Vec<&str> = message
        .split_whitespace()
        .map(|word| if word.contains("://") { "<url>" } else { word })
        .collect();
    words.join(" ").chars().take(PROBLEM_CHARS).collect()
}

fn runs(blocks: &[u64]) -> Vec<(u64, u64)> {
    let mut found: Vec<(u64, u64)> = Vec::new();
    for &block in blocks {
        match found.last_mut() {
            Some((_, end)) if *end + 1 == block => *end = block,
            _ => found.push((block, block)),
        }
    }
    found
}

fn windows(spans: &[(u64, u64)], window: u64) -> impl Iterator<Item = (u64, u64)> + '_ {
    spans.iter().flat_map(move |&(from, to)| {
        std::iter::successors(Some(from), move |start| {
            start.checked_add(window).filter(|next| *next <= to)
        })
        .map(move |start| (start, start.saturating_add(window - 1).min(to)))
    })
}

impl RawArchive {
    pub fn new(source: Arc<dyn RawSource>, store: ClickhouseTxRepository) -> Self {
        Self {
            source,
            dataset: None,
            store,
            status: Mutex::new(BackfillStatus::default()),
            cancelled: AtomicBool::new(false),
            halt: Notify::new(),
        }
    }

    pub fn with_dataset(self, dataset: Option<Arc<dyn RawSource>>) -> Self {
        Self { dataset, ..self }
    }

    pub fn has_dataset(&self) -> bool {
        self.dataset.is_some()
    }

    pub fn traces_apart(&self) -> bool {
        self.source.traces_apart()
    }

    pub fn dataset_traces(&self) -> bool {
        self.dataset
            .as_ref()
            .is_some_and(|dataset| dataset.traces_apart())
    }

    fn lock(&self) -> MutexGuard<'_, BackfillStatus> {
        self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn status(&self) -> BackfillStatus {
        self.lock().clone()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.halt.notify_waiters();
    }

    async fn unless_cancelled<T>(&self, work: impl Future<Output = T>) -> io::Result<T> {
        let halted = self.halt.notified();
        tokio::pin!(halted);
        halted.as_mut().enable();
        if self.cancelled.load(Ordering::SeqCst) {
            return Err(io::Error::other("cancelled"));
        }
        tokio::select! {
            done = work => Ok(done),
            () = halted => Err(io::Error::other("cancelled")),
        }
    }

    pub fn start(self: &Arc<Self>, from: u64, to: u64, traces: bool, dataset: bool) -> bool {
        self.start_spans(vec![(from, to)], traces, dataset)
    }

    pub fn start_blocks(self: &Arc<Self>, blocks: &[u64], traces: bool, dataset: bool) -> bool {
        let mut sorted = blocks.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        self.start_spans(runs(&sorted), traces, dataset)
    }

    fn start_spans(self: &Arc<Self>, spans: Vec<(u64, u64)>, traces: bool, dataset: bool) -> bool {
        let (Some(&(from, _)), Some(&(_, to))) = (spans.first(), spans.last()) else {
            return false;
        };
        let source = match (dataset, &self.dataset) {
            (true, Some(dataset)) => dataset.clone(),
            _ => self.source.clone(),
        };
        let traces = traces && source.traces_apart();
        {
            let mut status = self.lock();
            if status.running {
                return false;
            }
            *status = BackfillStatus {
                running: true,
                from_block: from,
                to_block: to,
                total: spans
                    .iter()
                    .map(|(first, last)| last.saturating_sub(*first).saturating_add(1))
                    .sum(),
                traces,
                ..BackfillStatus::default()
            };
        }
        self.cancelled.store(false, Ordering::SeqCst);
        let archive = self.clone();
        tokio::spawn(async move { archive.run(source.as_ref(), &spans, traces).await });
        true
    }

    async fn run(&self, source: &dyn RawSource, spans: &[(u64, u64)], mut traces: bool) {
        let window = source.window().max(1);
        let mut broken = 0;
        let mut note = None;
        for (start, end) in windows(spans, window) {
            if self.cancelled.load(Ordering::SeqCst) {
                note = Some("cancelled".to_owned());
                break;
            }
            if let Err(error) = self.blocks(source, start, end, &mut broken).await
                && !self.cancelled.load(Ordering::SeqCst)
            {
                tracing::warn!("raw blocks {start}..={end} were not stored: {error}");
                let size = end - start + 1;
                broken += 1;
                let mut status = self.lock();
                status.failed += size;
                status.done += size;
                status.problem = Some(scrubbed(&error.to_string()));
            }
            if traces && let Err(error) = self.trace(source, start, end).await {
                tracing::warn!("traces of {start}..={end} were not stored: {error}");
                traces = false;
                self.lock().note =
                    Some("no node served the traces, internal transfers are not stored".to_owned());
            }
            if self.cancelled.load(Ordering::SeqCst) {
                note = Some("cancelled".to_owned());
                break;
            }
            if broken >= GIVE_UP_AFTER {
                note = Some("stopped after repeated failures".to_owned());
                break;
            }
        }
        let mut status = self.lock();
        status.running = false;
        if self.cancelled.load(Ordering::SeqCst) {
            note = Some("cancelled".to_owned());
            status.problem = None;
        }
        if note.is_some() {
            status.note = note;
        }
    }

    async fn blocks(
        &self,
        source: &dyn RawSource,
        from: u64,
        to: u64,
        broken: &mut usize,
    ) -> io::Result<()> {
        let saved = self.store.raw_saved(from, to).await?;
        let missing: Vec<u64> = (from..=to).filter(|block| !saved.contains(block)).collect();
        self.lock().done += (to - from + 1).saturating_sub(missing.len() as u64);
        for (first, last) in runs(&missing) {
            match self.stored(source, first, last).await {
                Ok(()) => {
                    *broken = 0;
                    self.lock().done += last - first + 1;
                }
                Err(error) => {
                    if self.cancelled.load(Ordering::SeqCst) {
                        return Ok(());
                    }
                    self.lock().problem = Some(scrubbed(&error.to_string()));
                    self.one_by_one(source, first, last, broken).await;
                }
            }
        }
        Ok(())
    }

    async fn one_by_one(&self, source: &dyn RawSource, from: u64, to: u64, broken: &mut usize) {
        for block in from..=to {
            if *broken >= GIVE_UP_AFTER || self.cancelled.load(Ordering::SeqCst) {
                return;
            }
            let mut outcome = self.stored(source, block, block).await;
            for pause in PAUSES {
                if outcome.is_ok() || self.cancelled.load(Ordering::SeqCst) {
                    break;
                }
                if self
                    .unless_cancelled(tokio::time::sleep(pause))
                    .await
                    .is_err()
                {
                    break;
                }
                outcome = self.stored(source, block, block).await;
            }
            if self.cancelled.load(Ordering::SeqCst) {
                return;
            }
            match outcome {
                Ok(()) => *broken = 0,
                Err(error) => {
                    tracing::warn!("raw block {block} was not stored: {error}");
                    *broken += 1;
                    let mut status = self.lock();
                    status.failed += 1;
                    status.problem = Some(scrubbed(&error.to_string()));
                }
            }
            self.lock().done += 1;
        }
    }

    async fn stored(&self, source: &dyn RawSource, from: u64, to: u64) -> io::Result<()> {
        let blocks = self.unless_cancelled(source.raw_blocks(from, to)).await??;
        self.store.save_raw(&blocks).await
    }

    async fn trace(&self, source: &dyn RawSource, from: u64, to: u64) -> io::Result<()> {
        let saved: HashSet<u64> = self.store.raw_traced(from, to).await?;
        let missing: Vec<u64> = (from..=to).filter(|block| !saved.contains(block)).collect();
        for (first, last) in runs(&missing) {
            let traces = self.unless_cancelled(source.traces(first, last)).await??;
            self.store.save_raw_traces(&traces).await?;
        }
        Ok(())
    }

    pub async fn coverage(&self) -> io::Result<StoredRanges> {
        self.store.coverage_ranges().await
    }

    pub async fn page(&self, filter: &RawFilter) -> io::Result<RawPage> {
        self.store.raw_page(filter).await
    }

    pub fn spelled(&self, address: &EthAddress) -> String {
        self.source.spelled(address)
    }

    pub async fn native_rows(&self, rows: &[RawRow]) -> io::Result<Vec<NativeTransaction>> {
        let traces = if self.source.traces_apart() {
            self.store.raw_traces_of(rows).await?
        } else {
            HashMap::new()
        };
        Ok(rows
            .iter()
            .map(|row| {
                self.source.native(&RawParts {
                    chain: self.store.chain_id(),
                    key: &row.tx_hash,
                    place: place_of(row.block_number, row.tx_index, row.timestamp),
                    tx: &row.tx,
                    receipt: &row.receipt,
                    trace: traces.get(&row.tx_hash).unwrap_or(&Value::Null),
                })
            })
            .collect())
    }

    pub fn native(&self, tx_hash: &str, found: &RawTransaction) -> NativeTransaction {
        self.source.native(&RawParts {
            chain: self.store.chain_id(),
            key: &tx_key(tx_hash),
            place: place_of(found.block_number, found.tx_index, found.timestamp),
            tx: &found.tx,
            receipt: &found.receipt,
            trace: &found.trace,
        })
    }

    pub async fn missing(&self, hashes: &[String]) -> io::Result<Vec<String>> {
        let stored = self.store.raw_stored(hashes).await?;
        Ok(hashes
            .iter()
            .filter(|hash| !stored.contains(&tx_key(hash)))
            .cloned()
            .collect())
    }

    pub async fn transaction(
        &self,
        tx_hash: &str,
        block: Option<u64>,
    ) -> io::Result<Option<RawTransaction>> {
        let key = tx_key(tx_hash);
        if let Some(found) = self.store.raw_transaction(&key).await? {
            return Ok(Some(found));
        }
        let Some(block) = block else {
            return Ok(None);
        };
        let blocks = self.source.raw_blocks(block, block).await?;
        self.store.save_raw(&blocks).await?;
        self.store.raw_transaction(&key).await
    }
}

fn place_of(block: u64, index: u32, timestamp: u64) -> NativePlace {
    NativePlace {
        block,
        index,
        timestamp: (timestamp > 0).then_some(timestamp),
    }
}

impl RawArchive {
    fn filter(&self, query: &NativeQuery, offset: u64, limit: u32) -> RawFilter {
        RawFilter {
            from_block: query.span.map(|span| span.from_block()),
            to_block: query.span.map(|span| span.to_block()),
            address: query.address.as_ref().map(|address| self.spelled(address)),
            hashes: query.hashes.clone(),
            limit,
            offset,
        }
    }
}

#[async_trait::async_trait]
impl NativeTxSource for RawArchive {
    async fn stock(&self, query: &NativeQuery) -> io::Result<NativeStock> {
        let (transactions, blocks) = self.store.raw_totals(&self.filter(query, 0, 0)).await?;
        Ok(NativeStock {
            transactions,
            blocks,
        })
    }

    async fn transactions(
        &self,
        query: &NativeQuery,
        offset: u64,
        limit: u32,
    ) -> io::Result<Vec<NativeTransaction>> {
        let rows = self
            .store
            .raw_rows(&self.filter(query, offset, limit))
            .await?;
        self.native_rows(&rows).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_blocks_are_asked_in_contiguous_runs() {
        assert_eq!(runs(&[1, 2, 3, 7, 9, 10]), [(1, 3), (7, 7), (9, 10)]);
        assert!(runs(&[]).is_empty());
    }

    #[test]
    fn a_problem_never_carries_a_node_url() {
        assert_eq!(
            scrubbed("error for url (https://node.example/v3/secret): timed out"),
            "error for url <url> timed out"
        );
    }

    #[test]
    fn spans_are_cut_into_windows() {
        let cut: Vec<_> = windows(&[(1, 5), (9, 9)], 2).collect();
        assert_eq!(cut, [(1, 2), (3, 4), (5, 5), (9, 9)]);
    }
}

use std::{collections::HashMap, io};

use alloy_primitives::{B256, Bytes, TxHash, U256};
use futures::stream::BoxStream;

use domain::eth::{
    Actor, ActorHint, AddressLabel, BlockBucket, BlockRange, BlockRef, BlockSource, EthAddress,
    EthLog, EthReceipt, IndexCoverage, MinedTx, NativeMove, PoolCandidate, PoolInfo, PoolKey,
    TagSource,
};

#[async_trait::async_trait]
pub trait EthTxSource: Send + Sync {
    async fn txs(
        &self,
        lower_block: u64,
        highest_block: u64,
    ) -> BoxStream<'_, Result<MinedTx, io::Error>>;

    async fn refresh(
        &self,
        lower_block: u64,
        highest_block: u64,
    ) -> BoxStream<'_, Result<MinedTx, io::Error>> {
        self.txs(lower_block, highest_block).await
    }

    fn parallelism(&self) -> Option<usize> {
        None
    }

    async fn windows(&self, _span: BlockRange) -> Option<Vec<BlockRange>> {
        None
    }

    async fn available_until(&self) -> Option<u64> {
        None
    }
}

#[async_trait::async_trait]
pub trait EthTxRepository: Send + Sync {
    async fn indexed_blocks(
        &self,
        lower_block: u64,
        highest_block: u64,
    ) -> Result<Vec<u64>, io::Error>;

    async fn txs(&self, lower_block: u64, highest_block: u64) -> Result<Vec<MinedTx>, io::Error>;

    async fn save(
        &self,
        lower_block: u64,
        highest_block: u64,
        txs: &[MinedTx],
        source: BlockSource,
    ) -> Result<(), io::Error>;
}

#[async_trait::async_trait]
pub trait EthTxIndex: Send + Sync {
    fn persistent(&self) -> bool;

    async fn coverage(&self, span: BlockRange) -> Result<IndexCoverage, io::Error>;

    async fn histogram(
        &self,
        span: BlockRange,
        buckets: u32,
    ) -> Result<Vec<BlockBucket>, io::Error>;

    async fn txs_touching(
        &self,
        addresses: &[EthAddress],
        span: BlockRange,
        limit: usize,
    ) -> Result<Vec<MinedTx>, io::Error>;

    async fn txs_within(&self, span: BlockRange, limit: usize) -> Result<Vec<MinedTx>, io::Error>;
}

#[async_trait::async_trait]
pub trait EthTxCache: Send + Sync {
    async fn indexed_blocks(
        &self,
        lower_block: u64,
        highest_block: u64,
    ) -> Result<Vec<u64>, io::Error>;

    async fn remember_indexed(&self, blocks: &[u64]) -> Result<(), io::Error>;
}

#[async_trait::async_trait]
pub trait ActorRepository: Send + Sync {
    async fn actors(&self, addresses: &[EthAddress]) -> Result<Vec<Actor>, io::Error>;

    async fn remember(&self, actors: &[Actor]) -> Result<(), io::Error>;
}

#[async_trait::async_trait]
pub trait ActorResolver: Send + Sync {
    async fn resolve(
        &self,
        wanted: HashMap<EthAddress, Option<ActorHint>>,
    ) -> HashMap<EthAddress, Actor>;
}

#[async_trait::async_trait]
pub trait LabelProvider: Send + Sync {
    fn source(&self) -> &str;

    async fn fetch_labels_for(
        &self,
        addresses: &[EthAddress],
    ) -> Result<HashMap<EthAddress, Vec<AddressLabel>>, io::Error>;

    fn providers(&self) -> Vec<ProviderInfo> {
        Vec::new()
    }

    fn stored(&self) -> Vec<StoredLabel> {
        Vec::new()
    }

    async fn fetch(&self, request: FetchRequest) -> Result<RefetchProgress, RefetchError> {
        let _ = request;
        Err(RefetchError::Unsupported(
            "no provider of this chain can be asked".to_owned(),
        ))
    }

    fn progress(&self) -> RefetchProgress {
        RefetchProgress::default()
    }

    fn control(&self, control: QueueControl) {
        let _ = control;
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderInfo {
    pub name: String,
    pub refetchable: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredLabel {
    pub address: EthAddress,
    pub value: String,
    pub source: String,
    pub warning: bool,
    pub fetched_at: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FetchRequest {
    pub addresses: Vec<EthAddress>,
    pub force: bool,
    pub provider: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RefetchProgress {
    pub running: bool,
    pub paused: bool,
    pub provider: Option<String>,
    pub total: usize,
    pub done: usize,
    pub failed: usize,
    pub note: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueueControl {
    Pause,
    Resume,
    Cancel,
}

#[derive(Debug)]
pub enum RefetchError {
    Unsupported(String),
}

impl std::fmt::Display for RefetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RefetchError::Unsupported(reason) => write!(f, "{reason}"),
        }
    }
}

impl std::error::Error for RefetchError {}

#[derive(Debug)]
pub struct Reverted(String);

impl Reverted {
    pub fn new(detail: impl Into<String>) -> Self {
        Self(detail.into())
    }
}

impl std::fmt::Display for Reverted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "execution reverted: {}", self.0)
    }
}

impl std::error::Error for Reverted {}

pub fn reverted(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<Reverted>())
}

#[derive(Clone, Debug, Default)]
pub struct LogQuery {
    pub addresses: Vec<EthAddress>,
    pub events: Vec<B256>,
    pub topics: [Option<B256>; 3],
    pub from_block: u64,
    pub to_block: u64,
}

#[derive(Clone, Debug)]
pub struct FoundLog {
    pub log: EthLog,
    pub block: u64,
    pub tx_hash: TxHash,
}

pub type BlockMoves = (TxHash, Vec<NativeMove>);

#[async_trait::async_trait]
pub trait EthRpcSource: Send + Sync {
    async fn head_block(&self) -> Result<u64, io::Error>;

    async fn call(&self, to: &EthAddress, data: &[u8], block: BlockRef)
    -> Result<Bytes, io::Error>;

    async fn code(&self, address: &EthAddress, block: BlockRef) -> Result<Bytes, io::Error>;

    async fn receipt(&self, tx_hash: &TxHash) -> Result<Option<EthReceipt>, io::Error>;

    async fn mined(&self, _tx: &TxHash) -> Result<Option<MinedTx>, io::Error> {
        Ok(None)
    }

    async fn native_moves(&self, _tx: &TxHash) -> Result<Option<Vec<NativeMove>>, io::Error> {
        Ok(None)
    }

    async fn balance_at(
        &self,
        _owner: &EthAddress,
        _token: Option<&EthAddress>,
        _block: u64,
    ) -> Result<Option<U256>, io::Error> {
        Ok(None)
    }

    async fn logs(&self, _query: &LogQuery) -> Result<Option<Vec<FoundLog>>, io::Error> {
        Ok(None)
    }

    async fn block_time(&self, _block: u64) -> Result<Option<u64>, io::Error> {
        Ok(None)
    }

    fn told_moves(&self, _tx: &TxHash) -> Option<Vec<NativeMove>> {
        None
    }

    fn tells_moves_by_block(&self) -> bool {
        false
    }

    async fn native_moves_of_block(
        &self,
        _block: u64,
    ) -> Result<Option<Vec<BlockMoves>>, io::Error> {
        Ok(None)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourcedMoves {
    pub moves: Vec<NativeMove>,
    pub source: TagSource,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FoundMoves {
    pub tx: TxHash,
    pub moves: Vec<NativeMove>,
    pub exact: bool,
}

#[async_trait::async_trait]
pub trait NativeMoveSource: Send + Sync {
    fn source(&self) -> TagSource;

    fn by_block(&self) -> bool {
        false
    }

    async fn moves(&self, tx: &TxHash, block: u64) -> Result<Option<Vec<FoundMoves>>, io::Error>;
}

#[async_trait::async_trait]
pub trait NativeMoveRepository: Send + Sync {
    async fn native_moves(&self, tx: &TxHash) -> Result<Option<SourcedMoves>, io::Error>;

    async fn remember_native_moves(
        &self,
        found: &[BlockMoves],
        source: &TagSource,
    ) -> Result<(), io::Error>;
}

#[async_trait::async_trait]
pub trait PoolRegistry: Send + Sync {
    async fn resolve(&self, wanted: &[PoolCandidate]) -> HashMap<PoolKey, PoolInfo>;
}

#[async_trait::async_trait]
pub trait PoolRepository: Send + Sync {
    async fn pools(&self, keys: &[PoolKey]) -> Result<Vec<PoolInfo>, io::Error>;

    async fn remember(&self, pools: &[PoolInfo]) -> Result<(), io::Error>;
}

#[derive(Debug)]
pub enum ScreenerError {
    RateLimited,
    Upstream(String),
}

impl std::fmt::Display for ScreenerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ScreenerError::RateLimited => {
                write!(f, "the screener is rate limiting, try again in a minute")
            }
            ScreenerError::Upstream(message) => write!(f, "the screener failed: {message}"),
        }
    }
}

impl std::error::Error for ScreenerError {}

#[derive(Clone, Debug, Default)]
pub struct ScreenedActivity {
    pub events: Vec<domain::eth::ActivityEvent>,
    pub anchors: Vec<domain::eth::BlockAnchor>,
    pub cutoff_ms: Option<u64>,
}

#[async_trait::async_trait]
pub trait AddressScreener: Send + Sync {
    fn name(&self) -> &str;

    fn block_time_ms(&self) -> u64;

    async fn activity(
        &self,
        address: &EthAddress,
        until_ms: Option<u64>,
        max_events: usize,
    ) -> Result<ScreenedActivity, ScreenerError>;

    async fn history(
        &self,
        address: &EthAddress,
        span: HistorySpan,
        max_txs: usize,
    ) -> Result<HistoryList, ScreenerError>;
}

#[derive(Clone, Copy, Debug)]
pub struct HistorySpan {
    pub from_time: u64,
    pub to_time: u64,
    pub oldest_first: bool,
}

#[derive(Clone, Debug, Default)]
pub struct HistoryList {
    pub hashes: Vec<TxHash>,
    pub complete: bool,
}

#[derive(Clone, Debug, Default)]
pub struct HistoryPage {
    pub txs: Vec<MinedTx>,
    pub complete: bool,
}

#[async_trait::async_trait]
pub trait AddressHistory: Send + Sync {
    async fn txs(
        &self,
        address: &EthAddress,
        span: HistorySpan,
        limit: usize,
    ) -> Result<HistoryPage, io::Error>;
}

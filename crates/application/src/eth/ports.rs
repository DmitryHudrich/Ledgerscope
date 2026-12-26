use std::{collections::HashMap, io};

use alloy_primitives::{Bytes, TxHash};
use futures::stream::BoxStream;

use domain::eth::{
    Actor, ActorHint, AddressLabel, BlockBucket, BlockRange, BlockRef, BlockSource, EthAddress,
    EthReceipt, IndexCoverage, MinedTx, NativeMove, PoolCandidate, PoolInfo, PoolKey,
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

pub type BlockMoves = (TxHash, Vec<NativeMove>);

#[async_trait::async_trait]
pub trait EthRpcSource: Send + Sync {
    async fn head_block(&self) -> Result<u64, io::Error>;

    async fn call(&self, to: &EthAddress, data: &[u8], block: BlockRef)
    -> Result<Bytes, io::Error>;

    async fn code(&self, address: &EthAddress, block: BlockRef) -> Result<Bytes, io::Error>;

    async fn receipt(&self, tx_hash: &TxHash) -> Result<Option<EthReceipt>, io::Error>;

    async fn native_moves(&self, _tx: &TxHash) -> Result<Option<Vec<NativeMove>>, io::Error> {
        Ok(None)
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

#[async_trait::async_trait]
pub trait NativeMoveRepository: Send + Sync {
    async fn native_moves(&self, tx: &TxHash) -> Result<Option<Vec<NativeMove>>, io::Error>;

    async fn remember_native_moves(
        &self,
        tx: &TxHash,
        moves: &[NativeMove],
    ) -> Result<(), io::Error>;

    async fn remember_block_moves(&self, found: &[BlockMoves]) -> Result<(), io::Error> {
        for (tx, moves) in found {
            self.remember_native_moves(tx, moves).await?;
        }
        Ok(())
    }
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
}

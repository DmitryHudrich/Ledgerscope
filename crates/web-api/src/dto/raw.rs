use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};

use adapters::eth::{
    BackfillStatus, Capability, NodeData, RawArchive, RawPage, RawRow, RawTransaction, Served,
    StoredRanges, SurveyProgress,
};
use domain::native::NativeTransaction;

use super::native::NativeTransactionResponse;

#[derive(Deserialize, ToSchema)]
pub struct BackfillRequest {
    pub chain: Option<String>,
    #[serde(default)]
    pub from_block: u64,
    #[serde(default)]
    pub to_block: u64,
    #[serde(default)]
    pub blocks: Vec<u64>,
    #[serde(default)]
    pub traces: bool,
    #[serde(default)]
    pub dataset: bool,
}

#[derive(Deserialize, ToSchema)]
pub struct RawMissingRequest {
    pub chain: Option<String>,
    pub hashes: Vec<String>,
}

#[derive(Serialize, ToSchema)]
pub struct RawMissingResponse {
    pub missing: Vec<String>,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RawQuery {
    pub chain: Option<String>,
    pub block: Option<u64>,
}

#[derive(Deserialize, ToSchema)]
pub struct RawListRequest {
    pub chain: Option<String>,
    pub from_block: Option<u64>,
    pub to_block: Option<u64>,
    pub address: Option<String>,
    pub hashes: Option<Vec<String>>,
    pub limit: Option<u32>,
    pub offset: Option<u64>,
    #[serde(default)]
    pub native: bool,
}

#[derive(Serialize, ToSchema)]
pub struct RawRowResponse {
    block_number: u64,
    tx_index: u32,
    tx_hash: String,
    timestamp: u64,
    #[schema(value_type = Object)]
    tx: Value,
    #[schema(value_type = Object)]
    receipt: Value,
    native: Option<NativeTransactionResponse>,
}

impl RawRowResponse {
    fn new(row: RawRow, native: Option<&NativeTransaction>) -> Self {
        Self {
            block_number: row.block_number,
            tx_index: row.tx_index,
            tx_hash: row.tx_hash,
            timestamp: row.timestamp,
            tx: row.tx,
            receipt: row.receipt,
            native: native.map(Into::into),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct RawPageResponse {
    total: u64,
    stored_blocks: u64,
    rows: Vec<RawRowResponse>,
}

impl RawPageResponse {
    pub fn new(page: RawPage, native: &[NativeTransaction]) -> Self {
        Self {
            total: page.total,
            stored_blocks: page.stored_blocks,
            rows: page
                .rows
                .into_iter()
                .enumerate()
                .map(|(at, row)| RawRowResponse::new(row, native.get(at)))
                .collect(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct BackfillResponse {
    chain_id: u64,
    running: bool,
    from_block: u64,
    to_block: u64,
    done: u64,
    total: u64,
    failed: u64,
    traces: bool,
    note: Option<String>,
    problem: Option<String>,
    dataset_available: bool,
    traces_available: bool,
    dataset_traces_available: bool,
}

impl BackfillResponse {
    pub fn new(chain_id: u64, status: BackfillStatus, archive: &RawArchive) -> Self {
        Self {
            chain_id,
            running: status.running,
            from_block: status.from_block,
            to_block: status.to_block,
            done: status.done,
            total: status.total,
            failed: status.failed,
            traces: status.traces,
            note: status.note,
            problem: status.problem,
            dataset_available: archive.has_dataset(),
            traces_available: archive.traces_apart(),
            dataset_traces_available: archive.dataset_traces(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct RawTransactionResponse {
    block_number: u64,
    #[schema(value_type = Object)]
    tx: Value,
    #[schema(value_type = Object)]
    receipt: Value,
    #[schema(value_type = Object)]
    header: Value,
    #[schema(value_type = Object)]
    trace: Value,
    native: NativeTransactionResponse,
}

impl RawTransactionResponse {
    pub fn new(found: RawTransaction, native: &NativeTransaction) -> Self {
        Self {
            block_number: found.block_number,
            tx: found.tx,
            receipt: found.receipt,
            header: found.header,
            trace: found.trace,
            native: native.into(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct CapabilityResponse {
    name: &'static str,
    checked: bool,
    served: bool,
    from_block: Option<u64>,
}

#[derive(Serialize, ToSchema)]
pub struct NodeDataResponse {
    node: String,
    checked_at: u64,
    head: u64,
    capabilities: Vec<CapabilityResponse>,
}

impl From<NodeData> for NodeDataResponse {
    fn from(data: NodeData) -> Self {
        let capabilities = Capability::ALL
            .into_iter()
            .map(|capability| {
                let found = data.get(capability);
                CapabilityResponse {
                    name: capability.name(),
                    checked: found != Served::Unknown,
                    served: matches!(found, Served::From(_)),
                    from_block: match found {
                        Served::From(block) => Some(block),
                        Served::Unknown | Served::No => None,
                    },
                }
            })
            .collect();
        Self {
            node: data.node,
            checked_at: data.checked_at,
            head: data.head,
            capabilities,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct NodeSurveyResponse {
    running: bool,
    done: usize,
    total: usize,
    nodes: Vec<NodeDataResponse>,
}

impl NodeSurveyResponse {
    pub fn new(progress: SurveyProgress, nodes: Vec<NodeData>) -> Self {
        Self {
            running: progress.running,
            done: progress.done,
            total: progress.total,
            nodes: nodes.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct BlockSpanResponse {
    from: u64,
    to: u64,
}

#[derive(Serialize, ToSchema)]
pub struct StoredCoverageResponse {
    head: Option<u64>,
    indexed: Vec<BlockSpanResponse>,
    raw: Vec<BlockSpanResponse>,
    traces: Vec<BlockSpanResponse>,
}

impl StoredCoverageResponse {
    pub fn new(head: Option<u64>, ranges: StoredRanges) -> Self {
        let spans = |found: Vec<(u64, u64)>| {
            found
                .into_iter()
                .map(|(from, to)| BlockSpanResponse { from, to })
                .collect()
        };
        Self {
            head,
            indexed: spans(ranges.indexed),
            raw: spans(ranges.raw),
            traces: spans(ranges.traces),
        }
    }
}

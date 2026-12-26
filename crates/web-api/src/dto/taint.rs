use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use application::eth::{
    TaintGraph, TraceDirection,
    taint::{Asset, Holding, Origin, TaintMethod, TaintTrace, TaintedMove},
};
use domain::eth::{BlockRange, EthAddress};

use crate::dto::risk::{TraceRiskResponse, UsedRules};
use crate::dto::{ExtraLabels, GraphRequest, GraphResponse, TagSourceResponse};

#[derive(Debug, Deserialize, ToSchema)]
pub struct TaintRequest {
    #[serde(flatten)]
    pub graph: GraphRequest,

    #[serde(default)]
    pub min_share_bps: Option<u64>,

    #[serde(default)]
    pub stops: Vec<String>,

    #[serde(default)]
    pub direction: DirectionRequest,

    #[serde(default)]
    pub max_origins: Option<usize>,

    #[serde(default)]
    pub method: MethodRequest,

    #[serde(default)]
    pub compare: bool,

    #[serde(default)]
    pub rule_set: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MethodRequest {
    #[default]
    Haircut,
    Fifo,
    Poison,
}

impl From<MethodRequest> for TaintMethod {
    fn from(method: MethodRequest) -> Self {
        match method {
            MethodRequest::Haircut => TaintMethod::Haircut,
            MethodRequest::Fifo => TaintMethod::Fifo,
            MethodRequest::Poison => TaintMethod::Poison,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DirectionRequest {
    #[default]
    Forward,
    Backward,
    Both,
}

impl From<DirectionRequest> for TraceDirection {
    fn from(direction: DirectionRequest) -> Self {
        match direction {
            DirectionRequest::Forward => TraceDirection::Forward,
            DirectionRequest::Backward => TraceDirection::Backward,
            DirectionRequest::Both => TraceDirection::Both,
        }
    }
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Native,
    Token,
    Issued,
}

#[derive(Serialize, ToSchema)]
pub struct AssetResponse {
    kind: AssetKind,
    id: Option<String>,
}

impl From<&Asset> for AssetResponse {
    fn from(asset: &Asset) -> Self {
        match asset {
            Asset::Native => Self {
                kind: AssetKind::Native,
                id: None,
            },
            Asset::Token(token) => Self {
                kind: AssetKind::Token,
                id: Some(token.to_string()),
            },
            Asset::Issued(id) => Self {
                kind: AssetKind::Issued,
                id: Some(id.clone()),
            },
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct TaintFlowResponse {
    tx_hash: String,
    block_number: u64,
    timestamp: u64,
    slot: u32,
    kind: String,
    asset: AssetResponse,
    from: String,
    to: String,
    amount: String,
    tainted: String,
    share_bps: u64,
    source: Option<TagSourceResponse>,
    #[schema(example = "forward")]
    direction: &'static str,
}

impl TaintFlowResponse {
    fn new(moved: &TaintedMove, direction: &'static str) -> Self {
        Self {
            tx_hash: moved.tx_hash().to_string(),
            block_number: moved.meta().block_number(),
            timestamp: moved.meta().timestamp(),
            slot: moved.slot(),
            kind: moved.kind().as_str().to_owned(),
            asset: moved.asset().into(),
            from: moved.from().to_string(),
            to: moved.to().to_string(),
            amount: moved.amount().to_string(),
            tainted: moved.tainted().to_string(),
            share_bps: moved.share_bps(),
            source: moved.source().as_ref().map(TagSourceResponse::from),
            direction,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct TaintHoldingResponse {
    address: String,
    asset: AssetResponse,
    total: String,
    tainted: String,
}

impl TaintHoldingResponse {
    fn new(address: &EthAddress, asset: &Asset, holding: &Holding) -> Self {
        Self {
            address: address.to_string(),
            asset: asset.into(),
            total: holding.total().to_string(),
            tainted: holding.tainted().to_string(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct TaintOriginResponse {
    address: String,
    asset: AssetResponse,
    amount: String,
    upstream: bool,
}

impl From<&Origin> for TaintOriginResponse {
    fn from(origin: &Origin) -> Self {
        Self {
            address: origin.address().to_string(),
            asset: origin.asset().into(),
            amount: origin.amount().to_string(),
            upstream: origin.upstream(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct TaintReceivedResponse {
    asset: AssetResponse,
    amount: String,
}

#[derive(Serialize, ToSchema)]
pub struct TaintResponse {
    policy: String,
    #[schema(example = "both")]
    direction: &'static str,
    min_share_bps: u64,
    seeds: Vec<String>,
    sinks: Vec<String>,
    transit: Vec<String>,
    flows: Vec<TaintFlowResponse>,
    holdings: Vec<TaintHoldingResponse>,
    origins: Vec<TaintOriginResponse>,
    received: Vec<TaintReceivedResponse>,
    origins_considered: usize,
    risk: TraceRiskResponse,
}

fn transit_of(trace: &TaintTrace, into: &mut Vec<String>) {
    into.extend(
        trace
            .transit()
            .iter()
            .filter(|pool| {
                trace
                    .moves()
                    .iter()
                    .any(|moved| moved.from() == *pool || moved.to() == *pool)
            })
            .map(ToString::to_string),
    );
}

#[derive(Serialize, ToSchema)]
pub struct TaintGraphResponse {
    #[serde(flatten)]
    graph: GraphResponse,
    taint: TaintResponse,
}

impl TaintGraphResponse {
    pub fn new(
        traced: &TaintGraph,
        span: BlockRange,
        extra: &ExtraLabels,
        min_share_bps: u64,
        method: TaintMethod,
        rules: &UsedRules,
    ) -> Self {
        let mut transit = Vec::new();
        let mut flows = Vec::new();
        let mut holdings = Vec::new();
        if let Some(forward) = traced.forward() {
            transit_of(forward, &mut transit);
            flows.extend(
                forward
                    .moves()
                    .iter()
                    .map(|moved| TaintFlowResponse::new(moved, "forward")),
            );
            holdings.extend(forward.held().iter().map(|(address, asset, holding)| {
                TaintHoldingResponse::new(address, asset, holding)
            }));
        }
        let mut origins = Vec::new();
        let mut received = Vec::new();
        let mut origins_considered = 0;
        if let Some(backward) = traced.backward() {
            transit_of(backward.trace(), &mut transit);
            flows.extend(
                backward
                    .trace()
                    .moves()
                    .iter()
                    .map(|moved| TaintFlowResponse::new(moved, "backward")),
            );
            origins.extend(backward.origins().iter().map(TaintOriginResponse::from));
            received.extend(backward.received().iter().map(|(asset, amount)| {
                TaintReceivedResponse {
                    asset: asset.into(),
                    amount: amount.to_string(),
                }
            }));
            origins_considered = backward.considered();
        }
        transit.sort();
        transit.dedup();

        Self {
            graph: GraphResponse::new(traced.graph(), span, extra),
            taint: TaintResponse {
                policy: method.as_str().to_owned(),
                direction: traced.direction().as_str(),
                min_share_bps,
                seeds: traced.seeds().iter().map(ToString::to_string).collect(),
                sinks: traced.sinks().iter().map(ToString::to_string).collect(),
                transit,
                flows,
                holdings,
                origins,
                received,
                origins_considered,
                risk: TraceRiskResponse::new(traced, method, rules),
            },
        }
    }
}

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use application::{
    crossings::{CrossingLink, CrossingStatus, LinkSide, title},
    eth::{TaintGraph, TraceDirection},
    taint::{Asset, Holding, Origin, TaintMethod, TaintTrace, TaintedMove},
};
use domain::{
    chain::{self, Bucket},
    eth::{BlockRange, EthAddress, TagSource},
};

use crate::dto::registry::display_address;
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

    #[serde(default)]
    pub follow_bridges: Option<bool>,

    #[serde(default)]
    pub bridge_dataset: bool,

    #[serde(default)]
    pub reach_days: Option<u64>,
}

#[derive(Clone, Copy)]
pub struct Home(pub u64);

impl Home {
    pub fn place(self, bucket: &Bucket) -> String {
        match bucket {
            Bucket::Account(account) => {
                let shown = account
                    .eth()
                    .map_or_else(|| account.to_string(), |address| address.to_string());
                if account.chain() == self.0 {
                    shown
                } else {
                    format!("{}:{shown}", account.chain())
                }
            }
            Bucket::Output { chain, .. } => format!("{chain}:{bucket}"),
            Bucket::Bridge(_) => format!("bridge:{bucket}"),
        }
    }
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
    chain_id: u64,
    kind: AssetKind,
    id: Option<String>,
}

impl From<&Asset> for AssetResponse {
    fn from(asset: &Asset) -> Self {
        let (kind, id) = match &asset.kind {
            chain::AssetKind::Native => (AssetKind::Native, None),
            chain::AssetKind::Token(token) => (
                AssetKind::Token,
                Some(
                    token
                        .eth()
                        .map_or_else(|| token.to_string(), |address| address.to_string()),
                ),
            ),
            chain::AssetKind::Issued(id) => (AssetKind::Issued, Some(id.clone())),
        };
        Self {
            chain_id: asset.chain,
            kind,
            id,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct TaintFlowResponse {
    chain_id: u64,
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
    fn new(home: Home, moved: &TaintedMove, direction: &'static str) -> Self {
        Self {
            chain_id: moved.tx().chain(),
            tx_hash: moved.tx().to_string(),
            block_number: moved.meta().height,
            timestamp: moved.meta().time,
            slot: moved.slot(),
            kind: moved.kind().as_str().to_owned(),
            asset: moved.asset().into(),
            from: home.place(moved.from()),
            to: home.place(moved.to()),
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
    fn new(home: Home, address: &Bucket, asset: &Asset, holding: &Holding) -> Self {
        Self {
            address: home.place(address),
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

impl TaintOriginResponse {
    fn new(home: Home, origin: &Origin) -> Self {
        Self {
            address: home.place(origin.address()),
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

fn transit_of(home: Home, trace: &TaintTrace, into: &mut Vec<String>) {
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
            .map(|pool| home.place(pool)),
    );
}

#[derive(Serialize, ToSchema)]
pub struct TaintGraphResponse {
    #[serde(flatten)]
    graph: GraphResponse,
    peers: Vec<PeerGraphResponse>,
    crossings: Vec<CrossingLinkResponse>,
    taint: TaintResponse,
}

#[derive(Serialize, ToSchema)]
pub struct PeerGraphResponse {
    chain_id: u64,
    graph: GraphResponse,
}

#[derive(Serialize, ToSchema)]
pub struct LinkSideResponse {
    chain_id: u64,
    tx_hash: String,
    timestamp: u64,
    contract: String,
    party: Option<String>,
    token: Option<String>,
    amount: Option<String>,
}

impl From<&LinkSide> for LinkSideResponse {
    fn from(side: &LinkSide) -> Self {
        let shown = |address: &EthAddress| display_address(side.chain, address);
        Self {
            chain_id: side.chain,
            tx_hash: side.tx.to_string(),
            timestamp: side.time,
            contract: shown(&side.contract),
            party: side.party.as_ref().map(shown),
            token: side.token.as_ref().map(shown),
            amount: side.amount.map(|amount| amount.to_string()),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct CrossingLinkResponse {
    #[schema(example = "bridge:layerzero_oft:0x85664409")]
    node: String,
    #[schema(example = "layerzero_oft")]
    protocol: &'static str,
    name: &'static str,
    id: String,
    #[schema(example = "departure")]
    side: &'static str,
    network: Option<String>,
    network_chain: Option<u64>,
    recipient: Option<String>,
    #[schema(value_type = String, example = "linked")]
    status: CrossingStatus,
    near: LinkSideResponse,
    far: Option<LinkSideResponse>,
    source: TagSourceResponse,
}

impl CrossingLinkResponse {
    pub fn new(link: &CrossingLink) -> Self {
        Self {
            node: Home(link.near.chain).place(&Bucket::Bridge(link.order)),
            protocol: link.order.protocol,
            name: title(link.order.protocol),
            id: format!("0x{}", alloy_primitives::hex::encode(link.order.id)),
            side: link.side.as_str(),
            network: link.network.as_ref().map(|network| network.name.clone()),
            network_chain: link.network.as_ref().and_then(|network| network.chain),
            recipient: link.recipient.clone(),
            status: link.status,
            near: (&link.near).into(),
            far: link.far.as_ref().map(LinkSideResponse::from),
            source: (&TagSource::heuristic("bridge_order_id", 1)).into(),
        }
    }
}

impl TaintGraphResponse {
    pub fn new(
        traced: &TaintGraph,
        span: BlockRange,
        extra: &HashMap<u64, ExtraLabels>,
        min_share_bps: u64,
        method: TaintMethod,
        rules: &UsedRules,
    ) -> Self {
        let none = ExtraLabels::default();
        let home = Home(traced.near().chain);
        let mut transit = Vec::new();
        let mut flows = Vec::new();
        let mut holdings = Vec::new();
        if let Some(forward) = traced.forward() {
            transit_of(home, forward, &mut transit);
            flows.extend(
                forward
                    .moves()
                    .iter()
                    .map(|moved| TaintFlowResponse::new(home, moved, "forward")),
            );
            holdings.extend(forward.held().iter().map(|(address, asset, holding)| {
                TaintHoldingResponse::new(home, address, asset, holding)
            }));
        }
        let mut origins = Vec::new();
        let mut received = Vec::new();
        let mut origins_considered = 0;
        if let Some(backward) = traced.backward() {
            transit_of(home, backward.trace(), &mut transit);
            flows.extend(
                backward
                    .trace()
                    .moves()
                    .iter()
                    .map(|moved| TaintFlowResponse::new(home, moved, "backward")),
            );
            origins.extend(
                backward
                    .origins()
                    .iter()
                    .map(|origin| TaintOriginResponse::new(home, origin)),
            );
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
            graph: GraphResponse::new(
                &traced.near().graph,
                span,
                extra.get(&home.0).unwrap_or(&none),
            ),
            peers: traced
                .peers()
                .iter()
                .map(|leg| PeerGraphResponse {
                    chain_id: leg.chain,
                    graph: GraphResponse::new(
                        &leg.graph,
                        span,
                        extra.get(&leg.chain).unwrap_or(&none),
                    ),
                })
                .collect(),
            crossings: traced
                .links()
                .iter()
                .map(CrossingLinkResponse::new)
                .collect(),
            taint: TaintResponse {
                policy: method.as_str().to_owned(),
                direction: traced.direction().as_str(),
                min_share_bps,
                seeds: traced.seeds().iter().map(|seed| home.place(seed)).collect(),
                sinks: traced.sinks().iter().map(|sink| home.place(sink)).collect(),
                transit,
                flows,
                holdings,
                origins,
                received,
                origins_considered,
                risk: TraceRiskResponse::new(home, traced, method, rules),
            },
        }
    }
}

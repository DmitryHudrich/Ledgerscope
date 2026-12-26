use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use utoipa::{IntoParams, ToSchema};

use application::{
    eth::{
        TaintGraph,
        crossings::{Crossing, Peer},
        exposure::{CategoryShare, Exposure, ExposureRow},
        marks::{Mark, Marks},
        rules::{Rule, RuleDirection, RuleSet, Verdict},
        taint::TaintMethod,
    },
    risk::{FeedState, StoredRuleSet, Watch, WatchEvent},
};
use domain::{
    eth::{EthAddress, TagSource},
    registry::{Risk, RuleSetId},
};

use crate::dto::{
    TagSourceResponse,
    account::OwnerResponse,
    registry::{ChainRef, display_address, kind_schema},
    taint::AssetResponse,
};

const MAX_ROWS: usize = 500;

fn stamp(at: OffsetDateTime) -> String {
    at.format(&Rfc3339).unwrap_or_default()
}

pub struct UsedRules {
    pub id: Option<RuleSetId>,
    pub set: RuleSet,
}

#[derive(Serialize, ToSchema)]
pub struct MarkResponse {
    #[schema(example = "sanctioned_entity")]
    category: String,
    name: String,
    #[schema(schema_with = kind_schema::<Risk>)]
    risk: Risk,
    confidence: f32,
    source: TagSourceResponse,
    note: String,
    since: Option<u64>,
    until: Option<u64>,
}

impl From<&Mark> for MarkResponse {
    fn from(mark: &Mark) -> Self {
        Self {
            category: mark.category.clone(),
            name: mark.name.clone(),
            risk: mark.risk,
            confidence: mark.confidence,
            source: (&mark.source).into(),
            note: mark.note.clone(),
            since: mark.since,
            until: mark.until,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct AddressMarksResponse {
    address: String,
    marks: Vec<MarkResponse>,
}

pub fn marks_response(
    marks: &Marks,
    show: impl Fn(&EthAddress) -> String,
) -> Vec<AddressMarksResponse> {
    let mut rows: Vec<AddressMarksResponse> = marks
        .iter()
        .filter(|(_, marks)| !marks.is_empty())
        .map(|(address, marks)| AddressMarksResponse {
            address: show(address),
            marks: marks.iter().map(MarkResponse::from).collect(),
        })
        .collect();
    rows.sort_by(|a, b| a.address.cmp(&b.address));
    rows
}

#[derive(Serialize, ToSchema)]
pub struct ExposureRowResponse {
    address: String,
    #[schema(example = "arrived")]
    standing: &'static str,
    amount: String,
    share_bps: u64,
    hops: Option<u32>,
    first: Option<u64>,
    last: Option<u64>,
}

impl From<&ExposureRow> for ExposureRowResponse {
    fn from(row: &ExposureRow) -> Self {
        Self {
            address: row.address.to_string(),
            standing: row.standing.as_str(),
            amount: row.amount.to_string(),
            share_bps: row.share_bps,
            hops: row.hops,
            first: row.first,
            last: row.last,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct CategoryShareResponse {
    category: String,
    #[schema(schema_with = kind_schema::<Risk>)]
    risk: Risk,
    amount: String,
    share_bps: u64,
    direct: String,
    nearest: Option<u32>,
    addresses: usize,
}

impl From<&CategoryShare> for CategoryShareResponse {
    fn from(share: &CategoryShare) -> Self {
        Self {
            category: share.category.clone(),
            risk: share.risk,
            amount: share.amount.to_string(),
            share_bps: share.share_bps,
            direct: share.direct.to_string(),
            nearest: share.nearest,
            addresses: share.addresses,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct ExposureResponse {
    #[schema(example = "backward")]
    direction: &'static str,
    #[schema(example = "haircut")]
    method: &'static str,
    asset: AssetResponse,
    total: String,
    unattributed: String,
    categories: Vec<CategoryShareResponse>,
    rows: Vec<ExposureRowResponse>,
    rows_total: usize,
}

impl ExposureResponse {
    fn new(exposure: &Exposure, rows: usize) -> Self {
        Self {
            direction: exposure.direction.as_str(),
            method: exposure.method.as_str(),
            asset: (&exposure.asset).into(),
            total: exposure.total.to_string(),
            unattributed: exposure.unattributed.to_string(),
            categories: exposure
                .categories
                .iter()
                .map(CategoryShareResponse::from)
                .collect(),
            rows: exposure
                .rows
                .iter()
                .take(rows)
                .map(ExposureRowResponse::from)
                .collect(),
            rows_total: exposure.rows.len(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RuleDirectionDto {
    #[default]
    Any,
    Forward,
    Backward,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleDto {
    #[schema(example = "sanctions_direct")]
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    #[schema(schema_with = kind_schema::<Risk>)]
    pub min_risk: Option<Risk>,
    #[serde(default)]
    pub direction: RuleDirectionDto,
    #[serde(default)]
    pub max_hops: Option<u32>,
    #[serde(default)]
    pub min_share_bps: u64,
    #[schema(schema_with = kind_schema::<Risk>)]
    pub verdict: Risk,
}

impl From<RuleDto> for Rule {
    fn from(rule: RuleDto) -> Self {
        Self {
            id: rule.id,
            title: rule.title,
            categories: rule.categories,
            min_risk: rule.min_risk,
            direction: match rule.direction {
                RuleDirectionDto::Any => RuleDirection::Any,
                RuleDirectionDto::Forward => RuleDirection::Forward,
                RuleDirectionDto::Backward => RuleDirection::Backward,
            },
            max_hops: rule.max_hops,
            min_share_bps: rule.min_share_bps,
            verdict: rule.verdict,
        }
    }
}

impl From<&Rule> for RuleDto {
    fn from(rule: &Rule) -> Self {
        Self {
            id: rule.id.clone(),
            title: rule.title.clone(),
            categories: rule.categories.clone(),
            min_risk: rule.min_risk,
            direction: match rule.direction {
                RuleDirection::Any => RuleDirectionDto::Any,
                RuleDirection::Forward => RuleDirectionDto::Forward,
                RuleDirection::Backward => RuleDirectionDto::Backward,
            },
            max_hops: rule.max_hops,
            min_share_bps: rule.min_share_bps,
            verdict: rule.verdict,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct RuleSetResponse {
    id: Option<String>,
    name: String,
    version: u32,
    rules: Vec<RuleDto>,
    owner: Option<OwnerResponse>,
    created_at: Option<String>,
}

impl RuleSetResponse {
    pub fn standard() -> Self {
        Self::used(&UsedRules {
            id: None,
            set: RuleSet::standard(),
        })
    }

    fn used(used: &UsedRules) -> Self {
        Self {
            id: used.id.map(|id| id.to_string()),
            name: used.set.name.clone(),
            version: used.set.version,
            rules: used.set.rules.iter().map(RuleDto::from).collect(),
            owner: None,
            created_at: None,
        }
    }
}

impl From<&StoredRuleSet> for RuleSetResponse {
    fn from(stored: &StoredRuleSet) -> Self {
        Self {
            id: Some(stored.id.to_string()),
            name: stored.set.name.clone(),
            version: stored.set.version,
            rules: stored.set.rules.iter().map(RuleDto::from).collect(),
            owner: Some(OwnerResponse::new(stored.owner, None)),
            created_at: Some(stamp(stored.created_at)),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SaveRuleSetRequest {
    pub name: String,
    pub rules: Vec<RuleDto>,
}

#[derive(Serialize, ToSchema)]
pub struct VerdictResponse {
    rule: String,
    title: String,
    #[schema(schema_with = kind_schema::<Risk>)]
    risk: Risk,
    direction: &'static str,
    asset: AssetResponse,
    amount: String,
    share_bps: u64,
    nearest: Option<u32>,
    addresses: Vec<String>,
    grounds: Vec<MarkResponse>,
}

impl From<&Verdict> for VerdictResponse {
    fn from(verdict: &Verdict) -> Self {
        Self {
            rule: verdict.rule.clone(),
            title: verdict.title.clone(),
            risk: verdict.risk,
            direction: verdict.direction.as_str(),
            asset: (&verdict.asset).into(),
            amount: verdict.amount.to_string(),
            share_bps: verdict.share_bps,
            nearest: verdict.nearest,
            addresses: verdict.addresses.iter().map(ToString::to_string).collect(),
            grounds: verdict.grounds.iter().map(MarkResponse::from).collect(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct UnopenedResponse {
    address: String,
    asset: AssetResponse,
}

#[derive(Serialize, ToSchema)]
pub struct TraceRiskResponse {
    method: &'static str,
    seeds: Vec<String>,
    exposures: Vec<ExposureResponse>,
    compared: Vec<ExposureResponse>,
    marks: Vec<AddressMarksResponse>,
    verdicts: Vec<VerdictResponse>,
    rule_set: RuleSetResponse,
    unopened: Vec<UnopenedResponse>,
    gapped: bool,
}

impl TraceRiskResponse {
    pub fn new(traced: &TaintGraph, method: TaintMethod, rules: &UsedRules) -> Self {
        Self {
            method: method.as_str(),
            seeds: traced.seeds().iter().map(ToString::to_string).collect(),
            exposures: traced
                .exposures()
                .iter()
                .map(|exposure| ExposureResponse::new(exposure, MAX_ROWS))
                .collect(),
            compared: traced
                .compared()
                .iter()
                .map(|exposure| ExposureResponse::new(exposure, 0))
                .collect(),
            marks: marks_response(traced.marks(), ToString::to_string),
            verdicts: rules
                .set
                .judge(traced.exposures(), traced.marks())
                .iter()
                .map(VerdictResponse::from)
                .collect(),
            rule_set: RuleSetResponse::used(rules),
            unopened: traced
                .unopened()
                .iter()
                .map(|(address, asset)| UnopenedResponse {
                    address: address.to_string(),
                    asset: asset.into(),
                })
                .collect(),
            gapped: traced.gapped(),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RiskLookupRequest {
    pub chain: ChainRef,
    pub addresses: Vec<String>,
}

#[derive(Serialize, ToSchema)]
pub struct FeedResponse {
    #[schema(example = "ofac_sdn")]
    name: String,
    edition: String,
    entries: u64,
    refreshed_at: Option<String>,
    error: Option<String>,
}

impl From<&FeedState> for FeedResponse {
    fn from(feed: &FeedState) -> Self {
        Self {
            name: feed.name.clone(),
            edition: feed.edition.clone(),
            entries: feed.entries,
            refreshed_at: feed.refreshed_at.map(stamp),
            error: feed.error.clone(),
        }
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CrossingsQuery {
    pub chain: Option<String>,
    pub tx_hash: String,
    #[param(example = 1_798_316_214)]
    pub timestamp: u64,
}

#[derive(Serialize, ToSchema)]
pub struct CrossingSideResponse {
    chain_id: u64,
    tx_hash: String,
    #[schema(example = "departure")]
    side: &'static str,
    contract: String,
    party: Option<String>,
    amount: Option<String>,
}

impl CrossingSideResponse {
    pub fn new(chain_id: u64, tx_hash: String, crossing: &Crossing) -> Self {
        Self {
            chain_id,
            tx_hash,
            side: crossing.side.as_str(),
            contract: display_address(chain_id, &crossing.contract),
            party: crossing
                .party
                .as_ref()
                .map(|party| display_address(chain_id, party)),
            amount: crossing.amount.map(|amount| amount.to_string()),
        }
    }
}

#[derive(Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CrossingStatus {
    Linked,
    NotFound,
    ChainNotServed,
    Failed,
}

#[derive(Serialize, ToSchema)]
pub struct CrossingResponse {
    #[schema(example = "layerzero_oft")]
    protocol: &'static str,
    id: String,
    here: CrossingSideResponse,
    peer_chain: Option<u64>,
    peer_foreign: Option<u64>,
    status: CrossingStatus,
    there: Option<CrossingSideResponse>,
    source: TagSourceResponse,
}

impl CrossingResponse {
    pub fn new(
        here: CrossingSideResponse,
        crossing: &Crossing,
        status: CrossingStatus,
        there: Option<CrossingSideResponse>,
    ) -> Self {
        let (peer_chain, peer_foreign) = match crossing.peer {
            Some(Peer::Chain(chain)) => (Some(chain), None),
            Some(Peer::Foreign(raw)) => (None, Some(raw)),
            None => (None, None),
        };
        Self {
            protocol: crossing.protocol.as_str(),
            id: crossing.id.to_string(),
            here,
            peer_chain,
            peer_foreign,
            status,
            there,
            source: (&TagSource::heuristic("bridge_order_id", 1)).into(),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AddWatchesRequest {
    pub chain: ChainRef,
    pub addresses: Vec<String>,
    #[serde(default)]
    pub note: String,
}

#[derive(Serialize, ToSchema)]
pub struct AddedWatchesResponse {
    pub added: usize,
    pub addresses: Vec<String>,
}

#[derive(Serialize, ToSchema)]
pub struct WatchResponse {
    id: String,
    chain_id: u64,
    address: String,
    note: String,
    created_at: String,
    checked_at: Option<String>,
    error: Option<String>,
}

impl From<&Watch> for WatchResponse {
    fn from(watch: &Watch) -> Self {
        Self {
            id: watch.id.to_string(),
            chain_id: watch.chain_id,
            address: display_address(watch.chain_id, &watch.address),
            note: watch.note.clone(),
            created_at: stamp(watch.created_at),
            checked_at: watch.checked_at.map(stamp),
            error: watch.error.clone(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct WatchEventResponse {
    id: String,
    watch_id: String,
    #[schema(example = "reached_service")]
    kind: &'static str,
    tx_hash: Option<String>,
    counterparty: Option<String>,
    amount: Option<String>,
    symbol: String,
    decimals: Option<u8>,
    category: Option<String>,
    note: String,
    source: TagSourceResponse,
    at: String,
}

impl WatchEventResponse {
    pub fn new(event: &WatchEvent, chain_id: u64) -> Self {
        Self {
            id: event.id.to_string(),
            watch_id: event.watch.to_string(),
            kind: event.kind.as_str(),
            tx_hash: event.tx_hash.map(|hash| hash.to_string()),
            counterparty: event
                .counterparty
                .as_ref()
                .map(|address| display_address(chain_id, address)),
            amount: event.amount.map(|amount| amount.to_string()),
            symbol: event.symbol.clone(),
            decimals: event.decimals,
            category: event.category.clone(),
            note: event.note.clone(),
            source: (&event.source).into(),
            at: stamp(event.at),
        }
    }
}

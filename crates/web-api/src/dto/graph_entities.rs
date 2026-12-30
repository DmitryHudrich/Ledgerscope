use std::{
    collections::{BTreeMap, HashSet},
    str::FromStr,
};

use alloy_primitives::{TxHash, U256};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use application::eth::AddressGraph;
use application::registry::{
    Dismissal, EntityLink, GraphEntity, GraphMember, InterplayReport, LinkBasis, Overlay, Path,
    Suggestion,
    interplay::{Finding, NATIVE_ASSET, PairFlow, Place, Transfer},
};
use domain::{eth::InteractionKind, registry::AddressRole};

use crate::{
    dto::{
        TagSourceResponse, parse_address,
        registry::{
            ChainRef, ClusterResponse, EntityResponse, FactResponse, ProvenanceResponse,
            RelationResponse, display_address, kind_schema,
        },
    },
    routes::ApiError,
    state::ChainMeta,
};

fn path_name(path: Path) -> &'static str {
    match path {
        Path::Direct => "direct",
        Path::Cluster => "cluster",
        Path::Propagation => "propagation",
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct GraphEntitiesRequest {
    pub chain: ChainRef,
    pub addresses: Vec<String>,
}

#[derive(Serialize, ToSchema)]
pub struct GraphMemberResponse {
    address: String,
    #[schema(example = "propagation")]
    path: &'static str,
    #[schema(schema_with = kind_schema::<AddressRole>)]
    role: AddressRole,
    provenance: ProvenanceResponse,
    cluster_id: Option<String>,
    primary: bool,
}

impl GraphMemberResponse {
    fn new(chain_id: u64, member: &GraphMember) -> Self {
        Self {
            address: display_address(chain_id, &member.address),
            path: path_name(member.path),
            role: member.role,
            provenance: (&member.provenance).into(),
            cluster_id: member.cluster.map(|id| id.to_string()),
            primary: member.primary,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct GraphEntityResponse {
    entity: EntityResponse,
    members: Vec<GraphMemberResponse>,
    clusters: Vec<ClusterResponse>,
    facts: Vec<FactResponse>,
    relations: Vec<RelationResponse>,
}

impl GraphEntityResponse {
    fn new(chain_id: u64, graph: &GraphEntity) -> Self {
        Self {
            entity: (&graph.entity).into(),
            members: graph
                .members
                .iter()
                .map(|member| GraphMemberResponse::new(chain_id, member))
                .collect(),
            clusters: graph.clusters.iter().map(ClusterResponse::from).collect(),
            facts: graph.facts.iter().map(FactResponse::from).collect(),
            relations: graph.relations.iter().map(RelationResponse::from).collect(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct EntityLinkResponse {
    from: String,
    to: String,
    #[schema(example = "field")]
    kind: &'static str,
    #[schema(example = "telegram")]
    key: String,
    #[schema(example = "Telegram")]
    label: String,
    value: Option<String>,
    relation_id: Option<String>,
    provenance: Vec<ProvenanceResponse>,
}

impl From<&EntityLink> for EntityLinkResponse {
    fn from(link: &EntityLink) -> Self {
        let (kind, key, label, value, relation_id) = match &link.basis {
            LinkBasis::Field { key, label, value } => (
                "field",
                key.clone(),
                label.clone(),
                Some(value.clone()),
                None,
            ),
            LinkBasis::Relation { id, kind } => (
                "relation",
                kind.as_str().to_owned(),
                kind.as_str().replace('_', " "),
                None,
                Some(id.to_string()),
            ),
        };
        Self {
            from: link.from.to_string(),
            to: link.to.to_string(),
            kind,
            key,
            label,
            value,
            relation_id,
            provenance: link
                .provenance
                .iter()
                .map(ProvenanceResponse::from)
                .collect(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct GraphEntitiesResponse {
    chain_id: u64,
    entities: Vec<GraphEntityResponse>,
    links: Vec<EntityLinkResponse>,
    suggestions: Vec<SuggestionResponse>,
    dismissed: Vec<DismissalResponse>,
    unattributed: usize,
    truncated: bool,
}

#[derive(Serialize, ToSchema)]
pub struct SuggestionResponse {
    from: String,
    to: String,
    #[schema(example = "name:иван петров")]
    basis: String,
    #[schema(example = "Full name")]
    label: String,
    value: String,
}

impl From<&Suggestion> for SuggestionResponse {
    fn from(suggestion: &Suggestion) -> Self {
        Self {
            from: suggestion.low.to_string(),
            to: suggestion.high.to_string(),
            basis: suggestion.basis.clone(),
            label: suggestion.label.clone(),
            value: suggestion.value.clone(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct DismissalResponse {
    id: String,
    from: String,
    to: String,
    basis: String,
    label: String,
    value: String,
    created_at: String,
}

impl From<&Dismissal> for DismissalResponse {
    fn from(dismissal: &Dismissal) -> Self {
        Self {
            id: dismissal.id.to_string(),
            from: dismissal.low.to_string(),
            to: dismissal.high.to_string(),
            basis: dismissal.basis.clone(),
            label: dismissal.label.clone(),
            value: dismissal.value.clone(),
            created_at: dismissal
                .created_at
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap_or_default(),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DismissRequest {
    pub from: String,
    pub to: String,
    pub basis: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub value: String,
}

impl GraphEntitiesResponse {
    pub fn new(chain_id: u64, overlay: &Overlay) -> Self {
        Self {
            chain_id,
            entities: overlay
                .entities
                .iter()
                .map(|graph| GraphEntityResponse::new(chain_id, graph))
                .collect(),
            links: overlay.links.iter().map(EntityLinkResponse::from).collect(),
            suggestions: overlay
                .suggestions
                .iter()
                .map(SuggestionResponse::from)
                .collect(),
            dismissed: overlay
                .dismissed
                .iter()
                .map(DismissalResponse::from)
                .collect(),
            unattributed: overlay.unattributed,
            truncated: overlay.truncated,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TransferRequest {
    pub tx_hash: String,
    pub timestamp: u64,
    pub from: String,
    pub to: String,
    #[schema(example = "native")]
    pub asset: String,
    #[schema(example = "1000000000000000000")]
    pub amount: String,
}

impl TransferRequest {
    pub fn parse(&self, home: u64) -> Result<Transfer, ApiError> {
        let bad = |message: String| ApiError::new(axum::http::StatusCode::BAD_REQUEST, message);
        let tx_hash = TxHash::from_str(self.tx_hash.trim())
            .map_err(|_| bad(format!("{} is not a transaction hash", self.tx_hash)))?;
        let amount = U256::from_str_radix(self.amount.trim(), 10)
            .map_err(|_| bad(format!("{} is not a whole amount", self.amount)))?;
        let place = |raw: &str| -> Result<Place, ApiError> {
            let raw = raw.trim();
            let (chain, address) = match raw.split_once(':') {
                Some((chain, address)) => (
                    chain
                        .parse()
                        .map_err(|_| bad(format!("{raw} is not an address of a network")))?,
                    address,
                ),
                None => (home, raw),
            };
            Ok((chain, parse_address(address).map_err(bad)?))
        };
        let asset = self.asset.trim().to_lowercase();
        if asset.is_empty() || asset.len() > 128 {
            return Err(bad("the asset key must be 1 to 128 characters".to_owned()));
        }
        Ok(Transfer {
            tx_hash,
            timestamp: self.timestamp,
            from: place(&self.from)?,
            to: place(&self.to)?,
            asset,
            amount,
            resource: false,
        })
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct InterplayRequest {
    pub chain: ChainRef,
    pub transfers: Vec<TransferRequest>,
}

#[derive(Serialize, ToSchema)]
pub struct PairFlowResponse {
    from: String,
    to: String,
    asset: String,
    amount: String,
    count: usize,
    first: u64,
    last: u64,
}

impl From<&PairFlow> for PairFlowResponse {
    fn from(pair: &PairFlow) -> Self {
        Self {
            from: pair.from.to_string(),
            to: pair.to.to_string(),
            asset: pair.asset.clone(),
            amount: pair.amount.to_string(),
            count: pair.count,
            first: pair.first,
            last: pair.last,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct FindingResponse {
    #[schema(example = "forwarder")]
    signal: &'static str,
    directed: bool,
    from: String,
    to: String,
    via: Vec<String>,
    txs: Vec<String>,
    count: usize,
    first: u64,
    last: u64,
    detail: String,
    confidence: f32,
    source: TagSourceResponse,
}

impl FindingResponse {
    fn new(chain_id: u64, finding: &Finding) -> Self {
        Self {
            signal: finding.signal.as_str(),
            directed: finding.signal.directed(),
            from: finding.from.to_string(),
            to: finding.to.to_string(),
            via: finding
                .via
                .iter()
                .map(|(chain, address)| {
                    let shown = display_address(*chain, address);
                    if *chain == chain_id {
                        shown
                    } else {
                        format!("{chain}:{shown}")
                    }
                })
                .collect(),
            txs: finding.txs.iter().map(ToString::to_string).collect(),
            count: finding.count,
            first: finding.first,
            last: finding.last,
            detail: finding.detail.clone(),
            confidence: finding.signal.confidence(),
            source: (&finding.signal.source()).into(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct InterplayResponse {
    chain_id: u64,
    entities: Vec<EntityResponse>,
    pairs: Vec<PairFlowResponse>,
    findings: Vec<FindingResponse>,
    truncated: bool,
}

#[derive(Serialize, ToSchema)]
pub struct InterplayAssetResponse {
    #[schema(example = "eth")]
    key: String,
    symbol: String,
    decimals: Option<u8>,
}

#[derive(Serialize, ToSchema)]
pub struct InterplayScanResponse {
    #[serde(flatten)]
    report: InterplayResponse,
    transfers: usize,
    graph_truncated: bool,
    assets: Vec<InterplayAssetResponse>,
}

impl InterplayScanResponse {
    pub fn new(
        meta: &ChainMeta,
        report: &InterplayReport,
        graph: &AddressGraph,
        transfers: usize,
    ) -> Self {
        let mut assets = BTreeMap::from([(
            NATIVE_ASSET.to_owned(),
            (meta.native_symbol.clone(), Some(meta.native_decimals)),
        )]);
        for edge in graph.edges() {
            if let InteractionKind::AssetTransfer(moved) = edge.interaction().kind() {
                let asset = moved.asset();
                assets.insert(
                    format!("asset:{}", asset.id()),
                    (asset.symbol().to_owned(), Some(asset.decimals())),
                );
            }
        }
        for actor in graph.actors() {
            if let Some((symbol, decimals)) = actor.erc20() {
                assets.insert(actor.address().to_string(), (symbol.to_owned(), decimals));
            }
        }
        let used: HashSet<&str> = report
            .interplay
            .pairs
            .iter()
            .map(|pair| pair.asset.as_str())
            .collect();
        Self {
            report: InterplayResponse::new(meta.chain_id, report),
            transfers,
            graph_truncated: graph.truncated(),
            assets: assets
                .into_iter()
                .filter(|(key, _)| used.contains(key.as_str()))
                .map(|(key, (symbol, decimals))| InterplayAssetResponse {
                    key,
                    symbol,
                    decimals,
                })
                .collect(),
        }
    }
}

impl InterplayResponse {
    pub fn new(chain_id: u64, report: &InterplayReport) -> Self {
        Self {
            chain_id,
            entities: report.entities.iter().map(EntityResponse::from).collect(),
            pairs: report
                .interplay
                .pairs
                .iter()
                .map(PairFlowResponse::from)
                .collect(),
            findings: report
                .interplay
                .findings
                .iter()
                .map(|finding| FindingResponse::new(chain_id, finding))
                .collect(),
            truncated: report.interplay.truncated,
        }
    }
}

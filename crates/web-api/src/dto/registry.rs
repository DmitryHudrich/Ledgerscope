use axum::http::StatusCode;
use serde::{Deserialize, Deserializer, Serialize};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use utoipa::{
    IntoParams, ToSchema,
    openapi::{
        Array, ObjectBuilder, Type,
        schema::{Object, SchemaType},
    },
};
use uuid::Uuid;

use application::registry::{
    ApiKey, Attribution, BatchItem, BatchOutcome, Category, CategoryRef, Claim, ClaimPayload,
    Cluster, Effective, Entity, EntityDetail, EntityRef, ExchangeImport, ExchangeImported,
    ExchangeRow, Fact, Field, ImportedRow, Member, Operation, Page, Paged, Path, Provenance,
    ProvenanceInput, Relation, Resolved, RowOutcome, ScopeInput, Target, UnknownField, scope_label,
};
use domain::{
    account::{CanvasId, CaseId, LabelAccess, Owner, TeamId},
    chain::ChainFamily,
    eth::{EthAddress, SourceKind},
    registry::{
        AddressRole, ClaimStatus, EntityKind, FieldKind, Heuristic, KeyScope, Method, Names,
        RelationKind, Risk, Scope,
    },
};

use crate::{
    dto::account::{SharedTeamResponse, parse_id, shared_response},
    routes::ApiError,
    state::AppState,
};

pub fn kind_schema<K: Names>() -> Object {
    ObjectBuilder::new()
        .schema_type(SchemaType::Type(Type::String))
        .enum_values(Some(K::names()))
        .build()
}

pub fn kinds_schema<K: Names>() -> Array {
    Array::new(kind_schema::<K>())
}

fn stamp(at: OffsetDateTime) -> String {
    at.format(&Rfc3339).unwrap_or_default()
}

fn stamp_opt(at: Option<OffsetDateTime>) -> Option<String> {
    at.map(stamp)
}

pub fn parse_time(raw: Option<&str>, field: &str) -> Result<Option<OffsetDateTime>, ApiError> {
    raw.map(str::trim)
        .filter(|raw| !raw.is_empty())
        .map(|raw| {
            OffsetDateTime::parse(raw, &Rfc3339).map_err(|_| {
                ApiError::new(
                    StatusCode::BAD_REQUEST,
                    format!("{field} must be an RFC 3339 time, got {raw}"),
                )
            })
        })
        .transpose()
}

fn double<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(deserializer).map(Some)
}

pub fn display_address(chain_id: u64, address: &EthAddress) -> String {
    ChainFamily::of(chain_id).show(address)
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum ChainRef {
    Id(u64),
    Name(String),
}

impl ChainRef {
    pub fn resolve(&self, state: &AppState) -> Result<u64, ApiError> {
        match self {
            Self::Id(id) => Ok(*id),
            Self::Name(name) => resolve_chain(state, name),
        }
    }
}

pub fn resolve_chain(state: &AppState, raw: &str) -> Result<u64, ApiError> {
    if let Ok(id) = raw.trim().parse::<u64>() {
        return Ok(id);
    }
    state
        .chain(Some(raw))
        .map(|chain| chain.meta().chain_id)
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::NOT_FOUND,
                format!("chain {raw} is not served here, see /chains"),
            )
        })
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ScopeDto {
    Global,
    User,
    Team { team_id: String },
    Canvas { canvas_id: String },
    Case { case_id: String },
}

impl ScopeDto {
    pub fn input(&self) -> Result<ScopeInput, ApiError> {
        Ok(match self {
            Self::Global => ScopeInput::Global,
            Self::User => ScopeInput::User,
            Self::Team { team_id } => ScopeInput::Team {
                team_id: parse_id::<TeamId>(team_id, "team")?,
            },
            Self::Canvas { canvas_id } => ScopeInput::Canvas {
                canvas_id: parse_id::<CanvasId>(canvas_id, "canvas")?,
            },
            Self::Case { case_id } => ScopeInput::Case {
                case_id: parse_id::<CaseId>(case_id, "case")?,
            },
        })
    }
}

#[derive(Serialize, ToSchema)]
pub struct ScopeResponse {
    #[schema(example = "team")]
    kind: &'static str,
    id: Option<String>,
}

impl From<Scope> for ScopeResponse {
    fn from(scope: Scope) -> Self {
        let id = match scope {
            Scope::Global => None,
            Scope::Owned(Owner::User(user)) => Some(user.to_string()),
            Scope::Owned(Owner::Team(team)) => Some(team.to_string()),
            Scope::Canvas(canvas) => Some(canvas.to_string()),
            Scope::Case(case) => Some(case.to_string()),
        };
        Self {
            kind: scope_label(scope),
            id,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceKindDto {
    Heuristic,
    Provider,
    User,
    Agent,
}

impl From<SourceKind> for SourceKindDto {
    fn from(kind: SourceKind) -> Self {
        match kind {
            SourceKind::Heuristic => Self::Heuristic,
            SourceKind::Provider => Self::Provider,
            SourceKind::User => Self::User,
            SourceKind::Agent => Self::Agent,
        }
    }
}

impl From<SourceKindDto> for SourceKind {
    fn from(kind: SourceKindDto) -> Self {
        match kind {
            SourceKindDto::Heuristic => Self::Heuristic,
            SourceKindDto::Provider => Self::Provider,
            SourceKindDto::User => Self::User,
            SourceKindDto::Agent => Self::Agent,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct ProvenanceResponse {
    #[schema(schema_with = kind_schema::<Method>)]
    method: Method,
    source_kind: SourceKindDto,
    source_name: String,
    confidence: f32,
    evidence: String,
}

impl From<&Provenance> for ProvenanceResponse {
    fn from(provenance: &Provenance) -> Self {
        Self {
            method: provenance.method,
            source_kind: provenance.source_kind.into(),
            source_name: provenance.source_name.clone(),
            confidence: provenance.confidence.value(),
            evidence: provenance.evidence.clone(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ProvenanceRequest {
    #[schema(schema_with = kind_schema::<Method>)]
    pub method: Method,
    #[serde(default)]
    pub source_name: Option<String>,
    #[schema(minimum = 0.0, maximum = 1.0, example = 0.8)]
    pub confidence: f32,
    #[serde(default)]
    pub evidence: String,
}

impl From<ProvenanceRequest> for ProvenanceInput {
    fn from(request: ProvenanceRequest) -> Self {
        Self {
            method: request.method,
            source_name: request.source_name,
            confidence: request.confidence,
            evidence: request.evidence,
        }
    }
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PageQuery {
    #[param(minimum = 1, maximum = 500)]
    pub limit: Option<usize>,
    pub cursor: Option<String>,
}

impl PageQuery {
    pub fn page(&self) -> Result<Page, ApiError> {
        let after = match self.cursor.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(raw) => Some(
                Uuid::try_parse(raw)
                    .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "the cursor is broken"))?,
            ),
        };
        Ok(Page::new(self.limit, after))
    }
}

fn cursor(next: Option<Uuid>) -> Option<String> {
    next.map(|id| id.simple().to_string())
}

macro_rules! page {
    ($name:ident, $item:ty) => {
        #[derive(Serialize, ToSchema)]
        pub struct $name {
            items: Vec<$item>,
            next_cursor: Option<String>,
        }

        impl $name {
            pub fn new<T>(paged: &Paged<T>) -> Self
            where
                for<'a> $item: From<&'a T>,
            {
                Self {
                    items: paged.items.iter().map(<$item>::from).collect(),
                    next_cursor: cursor(paged.next),
                }
            }
        }
    };
}

page!(EntityPage, EntityResponse);
page!(MemberPage, MemberResponse);
page!(OperationPage, OperationResponse);
page!(AttributionPage, AttributionResponse);
page!(ClaimPage, ClaimResponse);

#[derive(Serialize, ToSchema)]
pub struct CategoryRefResponse {
    id: String,
    slug: String,
    name: String,
    #[schema(schema_with = kind_schema::<Risk>)]
    default_risk: Risk,
}

impl From<&CategoryRef> for CategoryRefResponse {
    fn from(category: &CategoryRef) -> Self {
        Self {
            id: category.id.to_string(),
            slug: category.slug.clone(),
            name: category.name.clone(),
            default_risk: category.default_risk,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct CategoryResponse {
    id: String,
    slug: String,
    name: String,
    parent_id: Option<String>,
    #[schema(schema_with = kind_schema::<Risk>)]
    default_risk: Risk,
    #[schema(no_recursion)]
    children: Vec<CategoryResponse>,
    created_at: String,
    updated_at: String,
}

impl CategoryResponse {
    pub fn flat(category: &Category) -> Self {
        Self {
            id: category.id.to_string(),
            slug: category.slug.as_str().to_owned(),
            name: category.name.as_str().to_owned(),
            parent_id: category.parent.map(|id| id.to_string()),
            default_risk: category.default_risk,
            children: Vec::new(),
            created_at: stamp(category.created_at),
            updated_at: stamp(category.updated_at),
        }
    }

    pub fn tree(categories: &[Category]) -> Vec<Self> {
        fn grow(
            categories: &[Category],
            parent: Option<domain::registry::CategoryId>,
            depth: usize,
        ) -> Vec<CategoryResponse> {
            if depth > categories.len() {
                return Vec::new();
            }
            categories
                .iter()
                .filter(|category| category.parent == parent)
                .map(|category| CategoryResponse {
                    children: grow(categories, Some(category.id), depth + 1),
                    ..CategoryResponse::flat(category)
                })
                .collect()
        }
        grow(categories, None, 0)
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateCategoryRequest {
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[schema(schema_with = kind_schema::<Risk>)]
    pub default_risk: Risk,
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct UpdateCategoryRequest {
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "double")]
    #[schema(value_type = Option<String>)]
    pub parent_id: Option<Option<String>>,
    #[serde(default)]
    #[schema(schema_with = kind_schema::<Risk>)]
    pub default_risk: Option<Risk>,
}

#[derive(Serialize, ToSchema)]
pub struct EntityRefResponse {
    id: String,
    name: String,
    #[schema(schema_with = kind_schema::<EntityKind>)]
    kind: EntityKind,
}

impl From<&EntityRef> for EntityRefResponse {
    fn from(entity: &EntityRef) -> Self {
        Self {
            id: entity.id.to_string(),
            name: entity.name.clone(),
            kind: entity.kind,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct EntityResponse {
    id: String,
    scope: ScopeResponse,
    shared_with: Vec<SharedTeamResponse>,
    #[schema(schema_with = kind_schema::<EntityKind>)]
    kind: EntityKind,
    name: String,
    aliases: Vec<String>,
    parent: Option<EntityRefResponse>,
    categories: Vec<CategoryRefResponse>,
    #[schema(schema_with = kind_schema::<Risk>)]
    risk: Option<Risk>,
    #[schema(schema_with = kind_schema::<Risk>)]
    risk_override: Option<Risk>,
    jurisdiction: Option<String>,
    website: Option<String>,
    description: String,
    created_by: String,
    created_at: String,
    updated_at: String,
}

impl From<&Entity> for EntityResponse {
    fn from(entity: &Entity) -> Self {
        Self {
            id: entity.id.to_string(),
            scope: entity.scope.into(),
            shared_with: shared_response(&entity.shared_with),
            kind: entity.kind,
            name: entity.name.clone(),
            aliases: entity.aliases.clone(),
            parent: entity.parent.as_ref().map(EntityRefResponse::from),
            categories: entity
                .categories
                .iter()
                .map(CategoryRefResponse::from)
                .collect(),
            risk: entity.risk(),
            risk_override: entity.risk_override,
            jurisdiction: entity.jurisdiction.clone(),
            website: entity.website.clone(),
            description: entity.description.clone(),
            created_by: entity.created_by.to_string(),
            created_at: stamp(entity.created_at),
            updated_at: stamp(entity.updated_at),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct EntityDetailResponse {
    entity: EntityResponse,
    children: Vec<EntityRefResponse>,
    facts: Vec<FactResponse>,
    relations: Vec<RelationResponse>,
    #[schema(example = "write")]
    access: &'static str,
}

impl From<&EntityDetail> for EntityDetailResponse {
    fn from(detail: &EntityDetail) -> Self {
        Self {
            entity: (&detail.entity).into(),
            children: detail
                .children
                .iter()
                .map(EntityRefResponse::from)
                .collect(),
            facts: detail.facts.iter().map(FactResponse::from).collect(),
            relations: detail
                .relations
                .iter()
                .map(RelationResponse::from)
                .collect(),
            access: match detail.access {
                LabelAccess::Read => "read",
                LabelAccess::Write => "write",
            },
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateEntityRequest {
    pub scope: ScopeDto,
    #[schema(schema_with = kind_schema::<EntityKind>)]
    pub kind: EntityKind,
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub jurisdiction: Option<String>,
    #[serde(default)]
    pub website: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    #[schema(schema_with = kind_schema::<Risk>)]
    pub risk_override: Option<Risk>,
    #[serde(default)]
    pub addresses: Vec<EntityAddressRequest>,
    #[serde(default)]
    pub provenance: Option<ProvenanceRequest>,
    #[serde(default)]
    pub share_with: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct EntityAddressRequest {
    pub chain: ChainRef,
    pub address: String,
    #[serde(default)]
    #[schema(schema_with = kind_schema::<AddressRole>)]
    pub role: Option<AddressRole>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AddEntityAddressesRequest {
    #[serde(default)]
    pub scope: Option<ScopeDto>,
    pub addresses: Vec<EntityAddressRequest>,
    #[serde(default)]
    pub provenance: Option<ProvenanceRequest>,
}

pub fn address_provenance(request: Option<ProvenanceRequest>) -> ProvenanceInput {
    request.map_or_else(
        || ProvenanceInput {
            method: Method::Manual,
            source_name: None,
            confidence: 1.0,
            evidence: String::new(),
        },
        ProvenanceInput::from,
    )
}

#[derive(Serialize, ToSchema)]
pub struct AddressFailure {
    pub chain_id: u64,
    pub address: String,
    #[schema(example = "conflict")]
    pub code: &'static str,
    pub error: String,
}

#[derive(Serialize, ToSchema)]
pub struct AddressBatchResponse {
    pub attributed: Vec<AttributionResponse>,
    pub already: Vec<String>,
    pub failed: Vec<AddressFailure>,
}

impl AddressBatchResponse {
    pub fn new(items: Vec<BatchItem>) -> Self {
        let mut out = Self {
            attributed: Vec::new(),
            already: Vec::new(),
            failed: Vec::new(),
        };
        for item in items {
            match item.outcome {
                BatchOutcome::Attributed(created) => {
                    out.attributed.push((&created.attribution).into());
                }
                BatchOutcome::AlreadyThere(id) => out.already.push(id.to_string()),
                BatchOutcome::Failed(error) => {
                    let error = ApiError::from(error);
                    out.failed.push(AddressFailure {
                        chain_id: item.chain_id,
                        address: display_address(item.chain_id, &item.address),
                        code: crate::routes::error_code(error.status()),
                        error: error.message().to_owned(),
                    });
                }
            }
        }
        out
    }
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ExchangeAddressRequest {
    pub chain: ChainRef,
    #[schema(example = "0x28c6c06298d514db089934071355e5743bf21d60")]
    pub address: String,
    #[serde(default)]
    #[schema(schema_with = kind_schema::<AddressRole>)]
    pub role: Option<AddressRole>,
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AddExchangeAddressesRequest {
    pub scope: ScopeDto,
    #[schema(example = "Binance")]
    pub exchange: String,
    #[serde(default)]
    #[schema(schema_with = kind_schema::<AddressRole>)]
    pub role: Option<AddressRole>,
    #[serde(default)]
    #[schema(example = "https://etherscan.io/accounts/label/binance")]
    pub source: Option<String>,
    #[serde(default)]
    #[schema(schema_with = kind_schema::<Method>)]
    pub method: Option<Method>,
    #[serde(default)]
    #[schema(minimum = 0.0, maximum = 1.0, example = 0.8)]
    pub confidence: Option<f32>,
    pub addresses: Vec<ExchangeAddressRequest>,
}

const EXCHANGE_CONFIDENCE: f32 = 0.8;

impl AddExchangeAddressesRequest {
    pub fn import(self, state: &AppState) -> Result<ExchangeImport, ApiError> {
        Ok(ExchangeImport {
            scope: self.scope.input()?,
            exchange: self.exchange,
            role: self.role,
            provenance: ProvenanceInput {
                method: self.method.unwrap_or(Method::Osint),
                source_name: None,
                confidence: self.confidence.unwrap_or(EXCHANGE_CONFIDENCE),
                evidence: self.source.unwrap_or_default(),
            },
            rows: self
                .addresses
                .into_iter()
                .map(|row| {
                    Ok(ExchangeRow {
                        chain_id: row.chain.resolve(state)?,
                        address: row.address,
                        role: row.role,
                        source: row.source,
                    })
                })
                .collect::<Result<_, ApiError>>()?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExchangeRowOutcome {
    Added,
    Already,
    Conflict,
    Repeated,
    WrongAddress,
    Failed,
}

#[derive(Serialize, ToSchema)]
pub struct ExchangeRowResponse {
    pub chain_id: u64,
    pub address: String,
    #[schema(schema_with = kind_schema::<AddressRole>)]
    pub role: AddressRole,
    pub outcome: ExchangeRowOutcome,
    pub attribution_id: Option<String>,
    pub held_by: Vec<EntityRefResponse>,
    pub message: Option<String>,
}

impl From<ImportedRow> for ExchangeRowResponse {
    fn from(row: ImportedRow) -> Self {
        let mut out = Self {
            chain_id: row.chain_id,
            address: row.address,
            role: row.role,
            outcome: ExchangeRowOutcome::Added,
            attribution_id: None,
            held_by: Vec::new(),
            message: None,
        };
        match row.outcome {
            RowOutcome::Added(id) => out.attribution_id = Some(id.to_string()),
            RowOutcome::AlreadyThere(id, held) => {
                out.outcome = ExchangeRowOutcome::Already;
                out.attribution_id = Some(id.to_string());
                if held != row.role {
                    out.message = Some(format!("the registry keeps it as {held}"));
                }
            }
            RowOutcome::Taken(others) => {
                out.outcome = ExchangeRowOutcome::Conflict;
                let names: Vec<&str> = others.iter().map(|entity| entity.name.as_str()).collect();
                out.message = Some(format!("already belongs to {}", names.join(", ")));
                out.held_by = others.iter().map(EntityRefResponse::from).collect();
            }
            RowOutcome::Repeated(first) => {
                out.outcome = ExchangeRowOutcome::Repeated;
                out.message = Some(format!("the same address as in row {}", first + 1));
            }
            RowOutcome::WrongAddress(message) => {
                out.outcome = ExchangeRowOutcome::WrongAddress;
                out.message = Some(message);
            }
            RowOutcome::Failed(error) => {
                out.outcome = ExchangeRowOutcome::Failed;
                out.message = Some(ApiError::from(error).message().to_owned());
            }
        }
        out
    }
}

#[derive(Serialize, ToSchema)]
pub struct ExchangeAddressesResponse {
    pub entity: Option<EntityResponse>,
    pub created: bool,
    pub attributed: usize,
    pub rows: Vec<ExchangeRowResponse>,
}

impl From<ExchangeImported> for ExchangeAddressesResponse {
    fn from(imported: ExchangeImported) -> Self {
        let rows: Vec<ExchangeRowResponse> = imported
            .rows
            .into_iter()
            .map(ExchangeRowResponse::from)
            .collect();
        Self {
            entity: imported.entity.as_ref().map(EntityResponse::from),
            created: imported.created,
            attributed: rows
                .iter()
                .filter(|row| row.outcome == ExchangeRowOutcome::Added)
                .count(),
            rows,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct CreatedEntityResponse {
    #[serde(flatten)]
    pub entity: EntityResponse,
    pub addresses: AddressBatchResponse,
}

#[derive(Serialize, ToSchema)]
pub struct UnknownFieldResponse {
    key: String,
    scope: ScopeResponse,
    facts: u64,
    entities: u64,
    retired_field: bool,
    samples: Vec<String>,
    last_seen: String,
}

impl From<&UnknownField> for UnknownFieldResponse {
    fn from(unknown: &UnknownField) -> Self {
        Self {
            key: unknown.key.clone(),
            scope: unknown.scope.into(),
            facts: unknown.facts,
            entities: unknown.entities,
            retired_field: unknown.retired_field,
            samples: unknown.samples.clone(),
            last_seen: stamp(unknown.last_seen),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AdoptUnknownRequest {
    pub field_id: String,
}

#[derive(Serialize, ToSchema)]
pub struct AdoptedResponse {
    pub adopted: u64,
    pub left: u64,
}

#[derive(Serialize, ToSchema)]
pub struct RetiredResponse {
    pub retired: u64,
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct UpdateEntityRequest {
    #[serde(default)]
    #[schema(schema_with = kind_schema::<EntityKind>)]
    pub kind: Option<EntityKind>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub aliases: Option<Vec<String>>,
    #[serde(default, deserialize_with = "double")]
    #[schema(value_type = Option<String>)]
    pub parent_id: Option<Option<String>>,
    #[serde(default)]
    pub categories: Option<Vec<String>>,
    #[serde(default, deserialize_with = "double")]
    #[schema(value_type = Option<String>)]
    pub jurisdiction: Option<Option<String>>,
    #[serde(default, deserialize_with = "double")]
    #[schema(value_type = Option<String>)]
    pub website: Option<Option<String>>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "double")]
    #[schema(schema_with = kind_schema::<Risk>)]
    pub risk_override: Option<Option<Risk>>,
    #[serde(default)]
    pub share_with: Option<Vec<String>>,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct EntitiesQuery {
    pub search: Option<String>,
    pub category: Option<String>,
    pub kind: Option<String>,
    #[param(minimum = 1, maximum = 500)]
    pub limit: Option<usize>,
    pub cursor: Option<String>,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ChainQuery {
    pub chain: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct ClusterResponse {
    id: String,
    scope: ScopeResponse,
    chain_id: u64,
    size: u64,
    created_by: String,
    created_at: String,
    updated_at: String,
    retired_at: Option<String>,
    merged_into: Option<String>,
}

impl From<&Cluster> for ClusterResponse {
    fn from(cluster: &Cluster) -> Self {
        Self {
            id: cluster.id.to_string(),
            scope: cluster.scope.into(),
            chain_id: cluster.chain_id,
            size: cluster.size,
            created_by: cluster.created_by.to_string(),
            created_at: stamp(cluster.created_at),
            updated_at: stamp(cluster.updated_at),
            retired_at: stamp_opt(cluster.retired_at),
            merged_into: cluster.merged_into.map(|id| id.to_string()),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct MemberResponse {
    chain_id: u64,
    address: String,
    #[schema(schema_with = kind_schema::<Heuristic>)]
    heuristic: Heuristic,
    added_by_op: String,
    added_at: String,
}

impl From<&Member> for MemberResponse {
    fn from(member: &Member) -> Self {
        Self {
            chain_id: member.chain_id,
            address: display_address(member.chain_id, &member.address),
            heuristic: member.heuristic,
            added_by_op: member.added_by_op.to_string(),
            added_at: stamp(member.added_at),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct OperationResponse {
    id: String,
    scope: ScopeResponse,
    #[schema(example = "cluster_merge")]
    kind: &'static str,
    reason: String,
    cluster_ids: Vec<String>,
    #[schema(value_type = Object)]
    payload: serde_json::Value,
    actor_id: String,
    actor_name: String,
    source_kind: SourceKindDto,
    source_name: String,
    reverts: Option<String>,
    reverted_by: Option<String>,
    created_at: String,
}

impl From<&Operation> for OperationResponse {
    fn from(op: &Operation) -> Self {
        Self {
            id: op.id.to_string(),
            scope: op.scope.into(),
            kind: op.kind.as_str(),
            reason: op.reason.clone(),
            cluster_ids: op.clusters.iter().map(ToString::to_string).collect(),
            payload: op.payload.clone(),
            actor_id: op.actor.to_string(),
            actor_name: op.actor_name.clone(),
            source_kind: op.source_kind.into(),
            source_name: op.source_name.clone(),
            reverts: op.reverts.map(|id| id.to_string()),
            reverted_by: op.reverted_by.map(|id| id.to_string()),
            created_at: stamp(op.created_at),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct ClusterChangeResponse {
    pub cluster: ClusterResponse,
    pub operation: OperationResponse,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateClusterRequest {
    pub scope: ScopeDto,
    pub chain: ChainRef,
    pub addresses: Vec<String>,
    #[serde(default = "manual")]
    #[schema(schema_with = kind_schema::<Heuristic>)]
    pub heuristic: Heuristic,
    pub reason: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AddMembersRequest {
    pub addresses: Vec<String>,
    #[serde(default = "manual")]
    #[schema(schema_with = kind_schema::<Heuristic>)]
    pub heuristic: Heuristic,
    pub reason: String,
}

fn manual() -> Heuristic {
    Heuristic::Manual
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MergeRequest {
    pub source_ids: Vec<String>,
    #[serde(default)]
    pub target_id: Option<String>,
    pub reason: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SplitRequest {
    pub addresses: Vec<String>,
    pub reason: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReasonRequest {
    pub reason: String,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ReasonQuery {
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TargetDto {
    Address { chain: ChainRef, address: String },
    Cluster { cluster_id: String },
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateAttributionRequest {
    pub scope: ScopeDto,
    pub target: TargetDto,
    pub entity_id: String,
    #[serde(default)]
    #[schema(schema_with = kind_schema::<AddressRole>)]
    pub role: Option<AddressRole>,
    #[serde(flatten)]
    pub provenance: ProvenanceRequest,
    #[serde(default)]
    pub valid_from: Option<String>,
    #[serde(default)]
    pub valid_to: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct TargetResponse {
    #[schema(example = "address")]
    r#type: &'static str,
    address: Option<String>,
    cluster_id: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct AttributionResponse {
    id: String,
    scope: ScopeResponse,
    chain_id: u64,
    target: TargetResponse,
    entity_id: String,
    #[schema(schema_with = kind_schema::<AddressRole>)]
    role: AddressRole,
    provenance: ProvenanceResponse,
    valid_from: Option<String>,
    valid_to: Option<String>,
    created_by: String,
    created_at: String,
    restored_from: Option<String>,
}

impl From<&Attribution> for AttributionResponse {
    fn from(attribution: &Attribution) -> Self {
        let target = match attribution.target {
            Target::Address(address) => TargetResponse {
                r#type: "address",
                address: Some(display_address(attribution.chain_id, &address)),
                cluster_id: None,
            },
            Target::Cluster(cluster) => TargetResponse {
                r#type: "cluster",
                address: None,
                cluster_id: Some(cluster.to_string()),
            },
        };
        Self {
            id: attribution.id.to_string(),
            scope: attribution.scope.into(),
            chain_id: attribution.chain_id,
            target,
            entity_id: attribution.entity.to_string(),
            role: attribution.role,
            provenance: (&attribution.provenance).into(),
            valid_from: stamp_opt(attribution.valid_from),
            valid_to: stamp_opt(attribution.valid_to),
            created_by: attribution.created_by.to_string(),
            created_at: stamp(attribution.created_at),
            restored_from: attribution.restored_from.map(|id| id.to_string()),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct CreatedAttributionResponse {
    pub attribution: AttributionResponse,
    pub operation_id: String,
}

#[derive(Serialize, ToSchema)]
pub struct EffectiveResponse {
    id: String,
    entity: Option<EntityRefResponse>,
    #[schema(example = "propagation")]
    path: &'static str,
    derived_from: Option<String>,
    support: usize,
    current: bool,
    scope: ScopeResponse,
    #[schema(schema_with = kind_schema::<AddressRole>)]
    role: AddressRole,
    #[schema(schema_with = kind_schema::<Method>)]
    method: Method,
    source_kind: SourceKindDto,
    source_name: String,
    confidence: f32,
    evidence: String,
    valid_from: Option<String>,
    valid_to: Option<String>,
}

impl From<&Effective> for EffectiveResponse {
    fn from(effective: &Effective) -> Self {
        let attribution = &effective.attribution;
        let provenance = &attribution.provenance;
        Self {
            id: attribution.id.to_string(),
            entity: effective.entity.as_ref().map(EntityRefResponse::from),
            path: match effective.path {
                Path::Direct => "direct",
                Path::Cluster => "cluster",
                Path::Propagation => "propagation",
            },
            derived_from: effective.derived_from.map(|id| id.to_string()),
            support: effective.support,
            current: effective.current,
            scope: attribution.scope.into(),
            role: attribution.role,
            method: provenance.method,
            source_kind: provenance.source_kind.into(),
            source_name: provenance.source_name.clone(),
            confidence: provenance.confidence.value(),
            evidence: provenance.evidence.clone(),
            valid_from: stamp_opt(attribution.valid_from),
            valid_to: stamp_opt(attribution.valid_to),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct ClusterBrief {
    id: String,
    size: u64,
    scope: ScopeResponse,
}

#[derive(Serialize, ToSchema)]
pub struct EntityBrief {
    id: String,
    name: String,
    #[schema(schema_with = kind_schema::<EntityKind>)]
    kind: EntityKind,
    parent: Option<EntityRefResponse>,
}

#[derive(Serialize, ToSchema)]
pub struct AddressResponse {
    chain_id: u64,
    address: String,
    #[schema(schema_with = kind_schema::<AddressRole>)]
    role: AddressRole,
    cluster: Option<ClusterBrief>,
    entity: Option<EntityBrief>,
    categories: Vec<CategoryRefResponse>,
    #[schema(schema_with = kind_schema::<Risk>)]
    risk: Option<Risk>,
    attribution: Option<EffectiveResponse>,
    attributions: Vec<EffectiveResponse>,
    labels: Vec<crate::dto::account::UserLabelResponse>,
}

impl AddressResponse {
    pub fn new(resolved: &Resolved, labels: Vec<crate::dto::account::UserLabelResponse>) -> Self {
        Self {
            chain_id: resolved.chain_id,
            address: display_address(resolved.chain_id, &resolved.address),
            role: resolved.role,
            cluster: resolved.cluster.as_ref().map(|cluster| ClusterBrief {
                id: cluster.id.to_string(),
                size: cluster.size,
                scope: cluster.scope.into(),
            }),
            entity: resolved.entity.as_ref().map(|entity| EntityBrief {
                id: entity.id.to_string(),
                name: entity.name.clone(),
                kind: entity.kind,
                parent: entity.parent.as_ref().map(EntityRefResponse::from),
            }),
            categories: resolved
                .entity
                .iter()
                .flat_map(|entity| entity.categories.iter())
                .map(CategoryRefResponse::from)
                .collect(),
            risk: resolved.entity.as_ref().and_then(Entity::risk),
            attribution: resolved.best().map(EffectiveResponse::from),
            attributions: resolved
                .attributions
                .iter()
                .map(EffectiveResponse::from)
                .collect(),
            labels,
        }
    }
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AtQuery {
    pub at: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LookupItem {
    pub chain: ChainRef,
    pub address: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LookupRequest {
    pub items: Vec<LookupItem>,
    #[serde(default)]
    pub at: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct FieldResponse {
    id: String,
    scope: ScopeResponse,
    key: String,
    label: String,
    #[schema(schema_with = kind_schema::<FieldKind>)]
    kind: FieldKind,
    #[schema(schema_with = kinds_schema::<EntityKind>)]
    applies_to: Vec<EntityKind>,
    multiple: bool,
    sensitive: bool,
    options: Vec<String>,
    position: i32,
    created_at: String,
    updated_at: String,
}

impl From<&Field> for FieldResponse {
    fn from(field: &Field) -> Self {
        Self {
            id: field.id.to_string(),
            scope: field.scope.into(),
            key: field.key.as_str().to_owned(),
            label: field.label.clone(),
            kind: field.kind,
            applies_to: field.applies_to.clone(),
            multiple: field.multiple,
            sensitive: field.sensitive,
            options: field.options.clone(),
            position: field.position,
            created_at: stamp(field.created_at),
            updated_at: stamp(field.updated_at),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateFieldRequest {
    pub scope: ScopeDto,
    pub key: String,
    pub label: String,
    #[schema(schema_with = kind_schema::<FieldKind>)]
    pub kind: FieldKind,
    #[serde(default)]
    #[schema(schema_with = kinds_schema::<EntityKind>)]
    pub applies_to: Vec<EntityKind>,
    #[serde(default = "yes")]
    pub multiple: bool,
    #[serde(default)]
    pub sensitive: bool,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub position: i32,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct UpdateFieldRequest {
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    #[schema(schema_with = kind_schema::<FieldKind>)]
    pub kind: Option<FieldKind>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    #[schema(schema_with = kinds_schema::<EntityKind>)]
    pub applies_to: Option<Vec<EntityKind>>,
    #[serde(default)]
    pub multiple: Option<bool>,
    #[serde(default)]
    pub sensitive: Option<bool>,
    #[serde(default)]
    pub options: Option<Vec<String>>,
    #[serde(default)]
    pub position: Option<i32>,
}

#[derive(Serialize, ToSchema)]
pub struct FactResponse {
    id: String,
    scope: ScopeResponse,
    field: String,
    known: bool,
    value: Option<String>,
    redacted: bool,
    provenance: ProvenanceResponse,
    observed_at: Option<String>,
    created_by: String,
    created_at: String,
}

impl From<&Fact> for FactResponse {
    fn from(fact: &Fact) -> Self {
        Self {
            id: fact.id.to_string(),
            scope: fact.scope.into(),
            field: fact.field_key.clone(),
            known: fact.known,
            value: fact.value.clone(),
            redacted: fact.value.is_none(),
            provenance: (&fact.provenance).into(),
            observed_at: stamp_opt(fact.observed_at),
            created_by: fact.created_by.to_string(),
            created_at: stamp(fact.created_at),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateFactRequest {
    pub scope: ScopeDto,
    pub field: String,
    pub value: String,
    #[serde(flatten)]
    pub provenance: ProvenanceRequest,
    #[serde(default)]
    pub observed_at: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct RelationResponse {
    id: String,
    scope: ScopeResponse,
    from: EntityRefResponse,
    to: EntityRefResponse,
    #[schema(schema_with = kind_schema::<RelationKind>)]
    kind: RelationKind,
    provenance: ProvenanceResponse,
    fact_ids: Vec<String>,
    valid_from: Option<String>,
    valid_to: Option<String>,
    created_by: String,
    created_at: String,
}

impl From<&Relation> for RelationResponse {
    fn from(relation: &Relation) -> Self {
        Self {
            id: relation.id.to_string(),
            scope: relation.scope.into(),
            from: (&relation.from).into(),
            to: (&relation.to).into(),
            kind: relation.kind,
            provenance: (&relation.provenance).into(),
            fact_ids: relation.facts.iter().map(ToString::to_string).collect(),
            valid_from: stamp_opt(relation.valid_from),
            valid_to: stamp_opt(relation.valid_to),
            created_by: relation.created_by.to_string(),
            created_at: stamp(relation.created_at),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateRelationRequest {
    pub scope: ScopeDto,
    pub to_entity_id: String,
    #[schema(schema_with = kind_schema::<RelationKind>)]
    pub kind: RelationKind,
    #[serde(flatten)]
    pub provenance: ProvenanceRequest,
    #[serde(default)]
    pub fact_ids: Vec<String>,
    #[serde(default)]
    pub valid_from: Option<String>,
    #[serde(default)]
    pub valid_to: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SubmitClaimRequest {
    pub scope: ScopeDto,
    #[schema(value_type = Object, example = json!({
        "kind": "fact",
        "payload": {
            "entity_id": "0193f0c2-…",
            "field": "twitter",
            "value": "@someone",
            "provenance": { "method": "osint", "confidence": 0.7, "evidence": "https://x.com/someone" }
        }
    }))]
    pub claim: ClaimPayload,
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct DecideClaimRequest {
    #[serde(default)]
    pub note: String,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ClaimsQuery {
    pub status: Option<String>,
    #[param(minimum = 1, maximum = 500)]
    pub limit: Option<usize>,
    pub cursor: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct ClaimResponse {
    id: String,
    scope: ScopeResponse,
    #[schema(value_type = Object)]
    claim: serde_json::Value,
    source_kind: SourceKindDto,
    source_name: String,
    confidence: f32,
    #[schema(schema_with = kind_schema::<ClaimStatus>)]
    status: ClaimStatus,
    created_by: String,
    created_at: String,
    decided_by: Option<String>,
    decided_at: Option<String>,
    decision_note: String,
    result_id: Option<String>,
}

impl From<&Claim> for ClaimResponse {
    fn from(claim: &Claim) -> Self {
        Self {
            id: claim.id.to_string(),
            scope: claim.scope.into(),
            claim: serde_json::to_value(&claim.payload).unwrap_or_default(),
            source_kind: claim.source_kind.into(),
            source_name: claim.source_name.clone(),
            confidence: claim.confidence.value(),
            status: claim.status,
            created_by: claim.created_by.to_string(),
            created_at: stamp(claim.created_at),
            decided_by: claim.decided_by.map(|user| user.to_string()),
            decided_at: stamp_opt(claim.decided_at),
            decision_note: claim.decision_note.clone(),
            result_id: claim.result_id.map(|id| id.to_string()),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct ApiKeyResponse {
    id: String,
    name: String,
    #[schema(schema_with = kind_schema::<KeyScope>)]
    scope: KeyScope,
    source_kind: SourceKindDto,
    created_at: String,
    last_used_at: Option<String>,
    revoked_at: Option<String>,
}

impl From<&ApiKey> for ApiKeyResponse {
    fn from(key: &ApiKey) -> Self {
        Self {
            id: key.id.to_string(),
            name: key.name.clone(),
            scope: key.scope,
            source_kind: key.source_kind.into(),
            created_at: stamp(key.created_at),
            last_used_at: stamp_opt(key.last_used_at),
            revoked_at: stamp_opt(key.revoked_at),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateApiKeyRequest {
    pub name: String,
    #[schema(schema_with = kind_schema::<KeyScope>)]
    pub scope: KeyScope,
    pub source_kind: SourceKindDto,
}

#[derive(Serialize, ToSchema)]
pub struct CreatedApiKeyResponse {
    pub key: ApiKeyResponse,
    pub token: String,
}

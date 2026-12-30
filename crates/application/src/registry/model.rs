use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use domain::{
    account::{CanvasId, CaseId, LabelAccess, TeamId, UserId},
    eth::{EthAddress, SourceKind},
    registry::{
        AddressRole, ApiKeyId, AttributionId, CategoryId, CategoryName, CategorySlug, ClaimId,
        ClaimStatus, ClusterId, Confidence, DismissalId, EntityId, EntityKind, FactId, FieldId,
        FieldKey, FieldKind, Heuristic, KeyScope, MemberId, Method, OperationId, OperationKind,
        RelationId, RelationKind, Risk, Scope, entity_risk,
    },
};

use crate::account::User;

#[derive(Clone, Debug)]
pub struct KeyGrant {
    pub id: ApiKeyId,
    pub name: String,
    pub scope: KeyScope,
    pub source_kind: SourceKind,
}

#[derive(Clone, Debug)]
pub enum Via {
    Session,
    Key(KeyGrant),
}

#[derive(Clone, Debug)]
pub struct Actor {
    pub user: User,
    pub via: Via,
    pub canvas: Option<CanvasId>,
}

impl Actor {
    pub fn session(user: User) -> Self {
        Self {
            user,
            via: Via::Session,
            canvas: None,
        }
    }

    pub fn on_canvas(self, canvas: Option<CanvasId>) -> Self {
        Self { canvas, ..self }
    }

    pub fn source_kind(&self) -> SourceKind {
        match &self.via {
            Via::Session => SourceKind::User,
            Via::Key(key) => key.source_kind,
        }
    }

    pub fn default_source_name(&self) -> String {
        match &self.via {
            Via::Session => self.user.name.as_str().to_owned(),
            Via::Key(key) => key.name.clone(),
        }
    }

    pub fn can_write(&self) -> bool {
        match &self.via {
            Via::Session => true,
            Via::Key(key) => key.scope == KeyScope::Write,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Visibility {
    pub user: Option<UserId>,
    pub teams: Vec<TeamId>,
    pub canvas: Option<CanvasId>,
    pub case: Option<CaseId>,
}

#[derive(Clone, Copy, Debug)]
pub struct Page {
    pub limit: usize,
    pub after: Option<Uuid>,
}

impl Page {
    pub const MAX: usize = 500;
    pub const DEFAULT: usize = 50;

    pub fn new(limit: Option<usize>, after: Option<Uuid>) -> Self {
        Self {
            limit: limit.unwrap_or(Self::DEFAULT).clamp(1, Self::MAX),
            after,
        }
    }

    pub fn fetch(&self) -> usize {
        self.limit + 1
    }
}

#[derive(Clone, Debug)]
pub struct Paged<T> {
    pub items: Vec<T>,
    pub next: Option<Uuid>,
}

impl<T> Paged<T> {
    pub fn cut(mut items: Vec<T>, page: &Page, id: impl Fn(&T) -> Uuid) -> Self {
        let more = items.len() > page.limit;
        items.truncate(page.limit);
        let next = if more { items.last().map(id) } else { None };
        Self { items, next }
    }
}

#[derive(Clone, Debug)]
pub struct Provenance {
    pub method: Method,
    pub source_kind: SourceKind,
    pub source_name: String,
    pub confidence: Confidence,
    pub evidence: String,
}

#[derive(Clone, Debug)]
pub struct Category {
    pub id: CategoryId,
    pub slug: CategorySlug,
    pub name: CategoryName,
    pub parent: Option<CategoryId>,
    pub default_risk: Risk,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CategoryRef {
    pub id: CategoryId,
    pub slug: String,
    pub name: String,
    pub default_risk: Risk,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EntityRef {
    pub id: EntityId,
    pub name: String,
    pub kind: EntityKind,
}

#[derive(Clone, Debug)]
pub struct Entity {
    pub id: EntityId,
    pub scope: Scope,
    pub shared_with: Vec<SharedTeam>,
    pub kind: EntityKind,
    pub name: String,
    pub aliases: Vec<String>,
    pub parent: Option<EntityRef>,
    pub categories: Vec<CategoryRef>,
    pub jurisdiction: Option<String>,
    pub website: Option<String>,
    pub description: String,
    pub risk_override: Option<Risk>,
    pub created_by: UserId,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedTeam {
    pub id: TeamId,
    pub name: String,
}

impl Entity {
    pub fn risk(&self) -> Option<Risk> {
        let risks: Vec<Risk> = self.categories.iter().map(|c| c.default_risk).collect();
        entity_risk(self.risk_override, &risks)
    }

    pub fn as_ref(&self) -> EntityRef {
        EntityRef {
            id: self.id,
            name: self.name.clone(),
            kind: self.kind,
        }
    }
}

#[derive(Clone, Debug)]
pub struct EntityDetail {
    pub entity: Entity,
    pub children: Vec<EntityRef>,
    pub facts: Vec<Fact>,
    pub relations: Vec<Relation>,
    pub access: LabelAccess,
}

#[derive(Clone, Debug)]
pub struct Cluster {
    pub id: ClusterId,
    pub scope: Scope,
    pub chain_id: u64,
    pub size: u64,
    pub created_by: UserId,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub retired_at: Option<OffsetDateTime>,
    pub merged_into: Option<ClusterId>,
}

#[derive(Clone, Debug)]
pub struct Member {
    pub id: MemberId,
    pub cluster: ClusterId,
    pub chain_id: u64,
    pub address: EthAddress,
    pub heuristic: Heuristic,
    pub added_by_op: OperationId,
    pub added_at: OffsetDateTime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Address(EthAddress),
    Cluster(ClusterId),
}

#[derive(Clone, Debug)]
pub struct Attribution {
    pub id: AttributionId,
    pub scope: Scope,
    pub chain_id: u64,
    pub target: Target,
    pub entity: EntityId,
    pub role: AddressRole,
    pub provenance: Provenance,
    pub valid_from: Option<OffsetDateTime>,
    pub valid_to: Option<OffsetDateTime>,
    pub created_by: UserId,
    pub created_at: OffsetDateTime,
    pub added_by_op: OperationId,
    pub restored_from: Option<AttributionId>,
}

impl Attribution {
    pub fn valid_at(&self, at: OffsetDateTime) -> bool {
        self.valid_from.is_none_or(|from| from <= at) && self.valid_to.is_none_or(|to| at < to)
    }

    pub fn overlaps(&self, from: Option<OffsetDateTime>, to: Option<OffsetDateTime>) -> bool {
        let starts_before_end = match (self.valid_from, to) {
            (Some(start), Some(end)) => start < end,
            _ => true,
        };
        let ends_after_start = match (self.valid_to, from) {
            (Some(end), Some(start)) => start < end,
            _ => true,
        };
        starts_before_end && ends_after_start
    }
}

#[derive(Clone, Debug)]
pub struct Operation {
    pub id: OperationId,
    pub scope: Scope,
    pub kind: OperationKind,
    pub reason: String,
    pub clusters: Vec<ClusterId>,
    pub payload: serde_json::Value,
    pub actor: UserId,
    pub actor_name: String,
    pub source_kind: SourceKind,
    pub source_name: String,
    pub reverts: Option<OperationId>,
    pub reverted_by: Option<OperationId>,
    pub created_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub struct Created {
    pub attribution: Attribution,
    pub operation: Operation,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub id: FieldId,
    pub scope: Scope,
    pub key: FieldKey,
    pub label: String,
    pub kind: FieldKind,
    pub applies_to: Vec<EntityKind>,
    pub multiple: bool,
    pub sensitive: bool,
    pub options: Vec<String>,
    pub position: i32,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

impl Field {
    pub fn applies(&self, kind: EntityKind) -> bool {
        self.applies_to.is_empty() || self.applies_to.contains(&kind)
    }
}

#[derive(Clone, Debug)]
pub struct Fact {
    pub id: FactId,
    pub scope: Scope,
    pub entity: EntityId,
    pub field: Option<FieldId>,
    pub field_key: String,
    pub known: bool,
    pub sensitive: bool,
    pub value: Option<String>,
    pub provenance: Provenance,
    pub observed_at: Option<OffsetDateTime>,
    pub created_by: UserId,
    pub created_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub struct Dismissal {
    pub id: DismissalId,
    pub user: UserId,
    pub low: EntityId,
    pub high: EntityId,
    pub basis: String,
    pub label: String,
    pub value: String,
    pub created_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub struct Relation {
    pub id: RelationId,
    pub scope: Scope,
    pub from: EntityRef,
    pub to: EntityRef,
    pub kind: RelationKind,
    pub provenance: Provenance,
    pub facts: Vec<FactId>,
    pub valid_from: Option<OffsetDateTime>,
    pub valid_to: Option<OffsetDateTime>,
    pub created_by: UserId,
    pub created_at: OffsetDateTime,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ScopeInput {
    Global,
    User,
    Team { team_id: TeamId },
    Canvas { canvas_id: CanvasId },
    Case { case_id: CaseId },
}

impl ScopeInput {
    pub fn of(scope: Scope) -> Self {
        match scope {
            Scope::Global => Self::Global,
            Scope::Owned(domain::account::Owner::User(_)) => Self::User,
            Scope::Owned(domain::account::Owner::Team(team_id)) => Self::Team { team_id },
            Scope::Canvas(canvas_id) => Self::Canvas { canvas_id },
            Scope::Case(case_id) => Self::Case { case_id },
        }
    }
}

#[derive(Clone, Debug)]
pub struct UnknownField {
    pub key: String,
    pub scope: Scope,
    pub facts: u64,
    pub entities: u64,
    pub retired_field: bool,
    pub samples: Vec<String>,
    pub last_seen: OffsetDateTime,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProvenanceInput {
    pub method: Method,
    #[serde(default)]
    pub source_name: Option<String>,
    pub confidence: f32,
    #[serde(default)]
    pub evidence: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TargetInput {
    Address { chain_id: u64, address: String },
    Cluster { cluster_id: ClusterId },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NewAttribution {
    pub target: TargetInput,
    pub entity_id: EntityId,
    #[serde(default)]
    pub role: Option<AddressRole>,
    pub provenance: ProvenanceInput,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub valid_from: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub valid_to: Option<OffsetDateTime>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NewFact {
    pub entity_id: EntityId,
    pub field: String,
    pub value: String,
    pub provenance: ProvenanceInput,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub observed_at: Option<OffsetDateTime>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NewRelation {
    pub from_entity: EntityId,
    pub to_entity: EntityId,
    pub kind: RelationKind,
    pub provenance: ProvenanceInput,
    #[serde(default)]
    pub facts: Vec<FactId>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub valid_from: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub valid_to: Option<OffsetDateTime>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", content = "payload", rename_all = "snake_case")]
pub enum ClaimPayload {
    Attribution(NewAttribution),
    Fact(NewFact),
    Relation(NewRelation),
}

impl ClaimPayload {
    pub fn confidence(&self) -> f32 {
        match self {
            Self::Attribution(new) => new.provenance.confidence,
            Self::Fact(new) => new.provenance.confidence,
            Self::Relation(new) => new.provenance.confidence,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Claim {
    pub id: ClaimId,
    pub scope: Scope,
    pub payload: ClaimPayload,
    pub source_kind: SourceKind,
    pub source_name: String,
    pub confidence: Confidence,
    pub status: ClaimStatus,
    pub created_by: UserId,
    pub created_at: OffsetDateTime,
    pub decided_by: Option<UserId>,
    pub decided_at: Option<OffsetDateTime>,
    pub decision_note: String,
    pub result_id: Option<Uuid>,
}

#[derive(Clone, Debug)]
pub struct ApiKey {
    pub id: ApiKeyId,
    pub user: UserId,
    pub name: String,
    pub scope: KeyScope,
    pub source_kind: SourceKind,
    pub created_at: OffsetDateTime,
    pub last_used_at: Option<OffsetDateTime>,
    pub revoked_at: Option<OffsetDateTime>,
}

#[derive(Clone, Debug)]
pub struct MintedKey {
    pub key: ApiKey,
    pub token: String,
}

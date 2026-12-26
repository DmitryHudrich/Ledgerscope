use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use utoipa::ToSchema;

use application::account::{
    CanvasShare, CanvasVersion, CaseGuest, DiscoveredNode, Discovery, HeaderEdit, LabelBatchItem,
    LabelSource, LabelVersion, Member, Membership, Opened, PublicLink, RpcHeader, RpcNode,
    SharedRpcNode, SourceInput, User, VisibleCanvas, VisibleLabel,
};
use application::registry::SharedTeam;
use domain::{
    account::{CanvasOpening, LabelAccess, Owner, ShareAccess, TeamId, TeamRole},
    eth::Currency,
    registry::Scope,
};

use crate::{
    dto::registry::{ScopeDto, SourceKindDto},
    routes::ApiError,
};

fn stamp(at: OffsetDateTime) -> String {
    at.format(&Rfc3339).unwrap_or_default()
}

pub fn team_ids(raw: &[String]) -> Result<Vec<TeamId>, ApiError> {
    raw.iter().map(|id| parse_id(id, "team")).collect()
}

#[derive(Serialize, ToSchema)]
pub struct SharedTeamResponse {
    pub id: String,
    pub name: String,
}

impl From<&SharedTeam> for SharedTeamResponse {
    fn from(team: &SharedTeam) -> Self {
        Self {
            id: team.id.to_string(),
            name: team.name.clone(),
        }
    }
}

pub fn shared_response(teams: &[SharedTeam]) -> Vec<SharedTeamResponse> {
    teams.iter().map(SharedTeamResponse::from).collect()
}

pub fn parse_id<T: std::str::FromStr>(raw: &str, what: &str) -> Result<T, ApiError> {
    raw.parse().map_err(|_| {
        ApiError::new(
            axum::http::StatusCode::BAD_REQUEST,
            format!("{raw} is not a {what} id"),
        )
    })
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoleDto {
    Owner,
    Admin,
    Editor,
    Viewer,
}

impl From<RoleDto> for TeamRole {
    fn from(role: RoleDto) -> Self {
        match role {
            RoleDto::Owner => Self::Owner,
            RoleDto::Admin => Self::Admin,
            RoleDto::Editor => Self::Editor,
            RoleDto::Viewer => Self::Viewer,
        }
    }
}

impl From<TeamRole> for RoleDto {
    fn from(role: TeamRole) -> Self {
        match role {
            TeamRole::Owner => Self::Owner,
            TeamRole::Admin => Self::Admin,
            TeamRole::Editor => Self::Editor,
            TeamRole::Viewer => Self::Viewer,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OpeningDto {
    Latest,
    Snapshot,
}

impl From<OpeningDto> for CanvasOpening {
    fn from(opening: OpeningDto) -> Self {
        match opening {
            OpeningDto::Latest => Self::Latest,
            OpeningDto::Snapshot => Self::Snapshot,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ShareDto {
    View,
    Edit,
}

impl From<ShareDto> for ShareAccess {
    fn from(access: ShareDto) -> Self {
        match access {
            ShareDto::View => Self::View,
            ShareDto::Edit => Self::Edit,
        }
    }
}

impl From<ShareAccess> for ShareDto {
    fn from(access: ShareAccess) -> Self {
        match access {
            ShareAccess::View => Self::View,
            ShareAccess::Edit => Self::Edit,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OwnerDto {
    User,
    Team { team_id: String },
}

impl OwnerDto {
    pub fn resolve(&self, user: &User) -> Result<Owner, ApiError> {
        match self {
            Self::User => Ok(Owner::User(user.id)),
            Self::Team { team_id } => Ok(Owner::Team(parse_id::<TeamId>(team_id, "team")?)),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct OwnerResponse {
    kind: &'static str,
    id: String,
    team_name: Option<String>,
}

impl OwnerResponse {
    pub fn new(owner: Owner, team_name: Option<String>) -> Self {
        match owner {
            Owner::User(user) => Self {
                kind: "user",
                id: user.to_string(),
                team_name: None,
            },
            Owner::Team(team) => Self {
                kind: "team",
                id: team.to_string(),
                team_name,
            },
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct AuthConfigResponse {
    pub enabled: bool,
    pub registration_open: bool,
    pub personal_rpc: bool,
    pub rpc_secrets: bool,
}

#[derive(Deserialize, ToSchema)]
pub struct RegisterRequest {
    pub email: String,
    pub name: String,
    pub password: String,
}

#[derive(Deserialize, ToSchema)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Deserialize, ToSchema)]
pub struct ProfileRequest {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    #[schema(example = "CHF")]
    pub currency: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct PasswordRequest {
    pub current: String,
    pub next: String,
}

#[derive(Serialize, ToSchema)]
pub struct UserResponse {
    id: String,
    email: String,
    name: String,
    created_at: String,
}

impl From<&User> for UserResponse {
    fn from(user: &User) -> Self {
        Self {
            id: user.id.to_string(),
            email: user.email.to_string(),
            name: user.name.to_string(),
            created_at: stamp(user.created_at),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct MeResponse {
    user: UserResponse,
    teams: Vec<TeamResponse>,
    registry_curator: bool,
    #[schema(example = "CHF")]
    currency: Option<String>,
}

impl MeResponse {
    pub fn new(
        user: &User,
        teams: &[Membership],
        registry_curator: bool,
        currency: Option<Currency>,
    ) -> Self {
        Self {
            user: user.into(),
            teams: teams.iter().map(TeamResponse::from).collect(),
            registry_curator,
            currency: currency.map(|currency| currency.to_string()),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct TeamResponse {
    id: String,
    name: String,
    role: RoleDto,
    members: usize,
    created_at: String,
}

impl From<&Membership> for TeamResponse {
    fn from(membership: &Membership) -> Self {
        Self {
            id: membership.team.id.to_string(),
            name: membership.team.name.to_string(),
            role: membership.role.into(),
            members: membership.members,
            created_at: stamp(membership.team.created_at),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct TeamDetailResponse {
    team: TeamResponse,
    members: Vec<MemberResponse>,
}

impl TeamDetailResponse {
    pub fn new(membership: &Membership, members: &[Member]) -> Self {
        Self {
            team: membership.into(),
            members: members.iter().map(MemberResponse::from).collect(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct MemberResponse {
    user: UserResponse,
    role: RoleDto,
    joined_at: String,
}

impl From<&Member> for MemberResponse {
    fn from(member: &Member) -> Self {
        Self {
            user: (&member.user).into(),
            role: member.role.into(),
            joined_at: stamp(member.joined_at),
        }
    }
}

#[derive(Deserialize, ToSchema)]
pub struct TeamRequest {
    pub name: String,
}

#[derive(Deserialize, ToSchema)]
pub struct AddMemberRequest {
    pub email: String,
    pub role: RoleDto,
}

#[derive(Deserialize, ToSchema)]
pub struct RoleRequest {
    pub role: RoleDto,
}

#[derive(Deserialize, ToSchema)]
pub struct CreateCanvasRequest {
    pub title: String,
    pub chain_id: u64,
    pub owner: OwnerDto,
    #[schema(value_type = Object)]
    pub document: serde_json::Value,
}

#[derive(Deserialize, ToSchema)]
pub struct UpdateCanvasRequest {
    pub version: i64,
    pub title: Option<String>,
    pub chain_id: Option<u64>,
    #[schema(value_type = Option<Object>)]
    pub document: Option<serde_json::Value>,
    pub opening: Option<OpeningDto>,
    pub snapshot_label: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct AutosaveRequest {
    #[schema(value_type = Object)]
    pub document: serde_json::Value,
}

#[derive(Serialize, ToSchema)]
pub struct VersionResponse {
    id: String,
    kind: &'static str,
    label: String,
    chain_id: u64,
    canvas_version: i64,
    created_by: String,
    author: String,
    created_at: String,
}

impl From<&CanvasVersion> for VersionResponse {
    fn from(version: &CanvasVersion) -> Self {
        Self {
            id: version.id.to_string(),
            kind: version.kind.as_str(),
            label: version.label.clone(),
            chain_id: version.chain_id,
            canvas_version: version.canvas_version,
            created_by: version.created_by.to_string(),
            author: version.author.clone(),
            created_at: stamp(version.created_at),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct CanvasResponse {
    id: String,
    title: String,
    chain_id: u64,
    version: i64,
    opening: &'static str,
    case_id: Option<String>,
    owner: OwnerResponse,
    access: &'static str,
    frozen: bool,
    created_by: String,
    updated_by: String,
    created_at: String,
    updated_at: String,
}

impl From<&VisibleCanvas> for CanvasResponse {
    fn from(canvas: &VisibleCanvas) -> Self {
        let summary = &canvas.summary;
        Self {
            id: summary.id.to_string(),
            title: summary.title.to_string(),
            chain_id: summary.chain_id,
            version: summary.version,
            opening: summary.opening.as_str(),
            case_id: summary.case.map(|case| case.to_string()),
            owner: OwnerResponse::new(summary.owner, canvas.team_name.clone()),
            access: canvas.access.as_str(),
            frozen: canvas.frozen,
            created_by: summary.created_by.to_string(),
            updated_by: summary.updated_by.to_string(),
            created_at: stamp(summary.created_at),
            updated_at: stamp(summary.updated_at),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct CanvasDocumentResponse {
    canvas: CanvasResponse,
    #[schema(value_type = Object)]
    document: serde_json::Value,
    opened: Option<VersionResponse>,
}

impl CanvasDocumentResponse {
    pub fn new(canvas: &VisibleCanvas, document: serde_json::Value, opened: &Opened) -> Self {
        Self {
            canvas: canvas.into(),
            document,
            opened: match opened {
                Opened::Head => None,
                Opened::Version(version) => Some(version.into()),
            },
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct PublicCanvasResponse {
    pub title: String,
    pub chain_id: u64,
    pub updated_at: String,
    #[schema(value_type = Object)]
    pub document: serde_json::Value,
}

impl PublicCanvasResponse {
    pub fn new(canvas: application::account::Canvas) -> Self {
        Self {
            title: canvas.summary.title.to_string(),
            chain_id: canvas.summary.chain_id,
            updated_at: stamp(canvas.summary.updated_at),
            document: canvas.document,
        }
    }
}

#[derive(Deserialize, ToSchema)]
pub struct TransferRequest {
    pub team_id: String,
}

#[derive(Deserialize, ToSchema)]
pub struct ShareRequest {
    pub email: String,
    pub access: ShareDto,
}

#[derive(Serialize, ToSchema)]
pub struct ShareResponse {
    user: UserResponse,
    access: ShareDto,
    created_at: String,
}

impl From<&CaseGuest> for ShareResponse {
    fn from(guest: &CaseGuest) -> Self {
        Self {
            user: (&guest.user).into(),
            access: guest.access.into(),
            created_at: stamp(guest.created_at),
        }
    }
}

impl From<&CanvasShare> for ShareResponse {
    fn from(share: &CanvasShare) -> Self {
        Self {
            user: (&share.user).into(),
            access: share.access.into(),
            created_at: stamp(share.created_at),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct LinkResponse {
    id: String,
    created_by: String,
    created_at: String,
    revoked_at: Option<String>,
}

impl From<&PublicLink> for LinkResponse {
    fn from(link: &PublicLink) -> Self {
        Self {
            id: link.id.to_string(),
            created_by: link.created_by.to_string(),
            created_at: stamp(link.created_at),
            revoked_at: link.revoked_at.map(stamp),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct NewLinkResponse {
    pub link: LinkResponse,
    pub token: String,
}

#[derive(Deserialize, ToSchema)]
pub struct CreateLabelRequest {
    pub chain_id: u64,
    pub address: String,
    pub value: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub source: Option<LabelSourceRequest>,
    #[serde(alias = "owner")]
    pub scope: ScopeDto,
    #[serde(default)]
    pub share_with: Vec<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct CreateLabelsRequest {
    pub chain_id: u64,
    pub addresses: Vec<String>,
    pub value: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub source: Option<LabelSourceRequest>,
    #[serde(alias = "owner")]
    pub scope: ScopeDto,
    #[serde(default)]
    pub share_with: Vec<String>,
}

#[derive(Serialize, ToSchema)]
pub struct LabelFailure {
    pub address: String,
    #[schema(example = "conflict")]
    pub code: &'static str,
    pub error: String,
}

#[derive(Serialize, ToSchema)]
pub struct LabelBatchResponse {
    pub created: Vec<UserLabelResponse>,
    pub failed: Vec<LabelFailure>,
}

impl LabelBatchResponse {
    pub fn new(items: Vec<LabelBatchItem>) -> Self {
        let mut out = Self {
            created: Vec::new(),
            failed: Vec::new(),
        };
        for item in items {
            match item.outcome {
                Ok(label) => out.created.push((&label).into()),
                Err(error) => {
                    let error = ApiError::from(error);
                    out.failed.push(LabelFailure {
                        address: item.address.to_string(),
                        code: crate::routes::error_code(error.status()),
                        error: error.message().to_owned(),
                    });
                }
            }
        }
        out
    }
}

#[derive(Serialize, ToSchema)]
pub struct LabelScopeResponse {
    #[schema(example = "team")]
    kind: &'static str,
    id: Option<String>,
    team_name: Option<String>,
}

impl LabelScopeResponse {
    fn new(scope: Scope, team_name: Option<String>) -> Self {
        let id = match scope {
            Scope::Global => None,
            Scope::Owned(Owner::User(user)) => Some(user.to_string()),
            Scope::Owned(Owner::Team(team)) => Some(team.to_string()),
            Scope::Canvas(canvas) => Some(canvas.to_string()),
            Scope::Case(case) => Some(case.to_string()),
        };
        Self {
            kind: scope.as_str(),
            id,
            team_name: matches!(scope, Scope::Owned(Owner::Team(_)))
                .then_some(team_name)
                .flatten(),
        }
    }
}

#[derive(Deserialize, ToSchema)]
pub struct UpdateLabelRequest {
    pub value: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub source: Option<LabelSourceRequest>,
    #[serde(default)]
    pub share_with: Option<Vec<String>>,
}

#[derive(Serialize, ToSchema)]
pub struct UserLabelResponse {
    id: String,
    chain_id: u64,
    address: String,
    value: String,
    note: String,
    owner: LabelScopeResponse,
    shared_with: Vec<SharedTeamResponse>,
    shared_via: Option<String>,
    writable: bool,
    source: LabelSourceResponse,
    created_by: String,
    created_at: String,
    updated_at: String,
}

impl From<&VisibleLabel> for UserLabelResponse {
    fn from(visible: &VisibleLabel) -> Self {
        let label = &visible.label;
        Self {
            id: label.id.to_string(),
            chain_id: label.chain_id,
            address: label.address.to_string(),
            value: label.value.to_string(),
            note: label.note.clone(),
            owner: LabelScopeResponse::new(label.scope, label.team_name.clone()),
            shared_with: shared_response(&label.shared_with),
            shared_via: visible.via.clone(),
            writable: visible.access == LabelAccess::Write,
            source: (&label.source).into(),
            created_by: label.created_by.to_string(),
            created_at: stamp(label.created_at),
            updated_at: stamp(label.updated_at),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LabelSourceRequest {
    #[serde(default)]
    pub kind: Option<SourceKindDto>,
    #[serde(default)]
    #[schema(example = "Arkham")]
    pub name: Option<String>,
    #[serde(default)]
    #[schema(example = "https://intel.arkm.com/explorer/address/0x…")]
    pub reference: Option<String>,
    #[serde(default)]
    #[schema(example = 100, maximum = 100)]
    pub confidence: Option<u8>,
    #[serde(default)]
    #[schema(max_length = 1000)]
    pub evidence: Option<String>,
}

impl From<LabelSourceRequest> for SourceInput {
    fn from(request: LabelSourceRequest) -> Self {
        Self {
            kind: request.kind.map(Into::into),
            name: request.name,
            reference: request.reference,
            confidence: request.confidence,
            evidence: request.evidence,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct LabelSourceResponse {
    kind: SourceKindDto,
    name: String,
    reference: String,
    confidence: u8,
    evidence: String,
}

impl From<&LabelSource> for LabelSourceResponse {
    fn from(source: &LabelSource) -> Self {
        Self {
            kind: source.kind.into(),
            name: source.name.clone(),
            reference: source.reference.clone(),
            confidence: source.confidence,
            evidence: source.evidence.clone(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct LabelVersionResponse {
    id: String,
    label_id: String,
    value: String,
    note: String,
    source: LabelSourceResponse,
    changed_by: String,
    changed_by_name: String,
    created_at: String,
    current: bool,
}

impl LabelVersionResponse {
    pub fn list(versions: &[LabelVersion]) -> Vec<Self> {
        versions
            .iter()
            .enumerate()
            .map(|(index, version)| Self {
                id: version.id.to_string(),
                label_id: version.label.to_string(),
                value: version.value.to_string(),
                note: version.note.clone(),
                source: (&version.source).into(),
                changed_by: version.changed_by.to_string(),
                changed_by_name: version.changed_by_name.clone(),
                created_at: stamp(version.created_at),
                current: index == 0,
            })
            .collect()
    }
}

#[derive(Serialize, ToSchema)]
pub struct LabelVersionDeletedResponse {
    pub label: Option<UserLabelResponse>,
}

#[derive(Deserialize, ToSchema)]
pub struct AddRpcNodeRequest {
    pub chain_id: u64,
    pub url: String,
    #[serde(default)]
    pub headers: Vec<RpcHeaderInput>,
}

#[derive(Deserialize, ToSchema)]
pub struct RpcHeaderInput {
    pub name: String,
    #[serde(default)]
    pub value: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct UpdateRpcNodeRequest {
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: Option<Vec<RpcHeaderInput>>,
    #[serde(default)]
    pub enabled: Option<bool>,
}

impl RpcHeaderInput {
    pub fn into_header(self) -> Result<RpcHeader, String> {
        match self.value {
            Some(value) => Ok(RpcHeader {
                name: self.name,
                value,
            }),
            None => Err(format!("the header {} needs a value", self.name.trim())),
        }
    }

    pub fn into_edit(self) -> HeaderEdit {
        HeaderEdit {
            name: self.name,
            value: self.value,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct RpcNodeResponse {
    id: String,
    chain_id: u64,
    label: String,
    headers: Vec<String>,
    enabled: bool,
    created_at: String,
}

impl From<&RpcNode> for RpcNodeResponse {
    fn from(node: &RpcNode) -> Self {
        Self {
            id: node.id.to_string(),
            chain_id: node.chain_id,
            label: reqwest::Url::parse(&node.url)
                .map(|url| adapters::eth::node_label(&url))
                .unwrap_or_else(|_| "?".to_owned()),
            headers: node
                .headers
                .iter()
                .map(|header| header.name.clone())
                .collect(),
            enabled: node.enabled,
            created_at: stamp(node.created_at),
        }
    }
}

#[derive(Deserialize, ToSchema)]
pub struct AddSharedRpcNodeRequest {
    pub chain_id: u64,
    pub url: String,
    #[serde(default)]
    pub headers: Vec<RpcHeaderInput>,
}

#[derive(Deserialize, ToSchema)]
pub struct UpdateSharedRpcNodeRequest {
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: Option<Vec<RpcHeaderInput>>,
    #[serde(default)]
    pub enabled: Option<bool>,
}

#[derive(Deserialize, ToSchema)]
pub struct DiscoverRequest {
    pub chain_id: u64,
    #[serde(default)]
    pub refresh: bool,
}

#[derive(Deserialize, ToSchema)]
pub struct DiscoveredBatchRequest {
    pub chain_id: u64,
    pub urls: Vec<String>,
}

#[derive(Serialize, ToSchema)]
pub struct SharedRpcNodeResponse {
    id: String,
    chain_id: u64,
    label: String,
    headers: Vec<String>,
    enabled: bool,
    source: String,
    created_at: String,
}

impl From<&SharedRpcNode> for SharedRpcNodeResponse {
    fn from(node: &SharedRpcNode) -> Self {
        Self {
            id: node.id.to_string(),
            chain_id: node.chain_id,
            label: reqwest::Url::parse(&node.url)
                .map(|url| adapters::eth::node_label(&url))
                .unwrap_or_else(|_| "?".to_owned()),
            headers: node
                .headers
                .iter()
                .map(|header| header.name.clone())
                .collect(),
            enabled: node.enabled,
            source: node.source.clone(),
            created_at: stamp(node.created_at),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct DiscoveredNodeResponse {
    url: String,
    latency_ms: u64,
    head: u64,
    lagging: bool,
    added: bool,
}

impl DiscoveredNodeResponse {
    pub fn new(node: DiscoveredNode, added: bool) -> Self {
        Self {
            url: node.url,
            latency_ms: node.latency_ms,
            head: node.head,
            lagging: node.lagging,
            added,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct FailedNodeResponse {
    url: String,
    reason: String,
}

#[derive(Serialize, ToSchema)]
pub struct DiscoveredBatchResponse {
    added: Vec<SharedRpcNodeResponse>,
    failed: Vec<FailedNodeResponse>,
}

impl DiscoveredBatchResponse {
    pub fn new(added: &[SharedRpcNode], failed: Vec<(String, String)>) -> Self {
        Self {
            added: added.iter().map(SharedRpcNodeResponse::from).collect(),
            failed: failed
                .into_iter()
                .map(|(url, reason)| FailedNodeResponse { url, reason })
                .collect(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct DiscoveryResponse {
    chain_id: u64,
    running: bool,
    total: usize,
    probed: usize,
    found: Vec<DiscoveredNodeResponse>,
    error: Option<String>,
    started_at: String,
}

impl DiscoveryResponse {
    pub fn new(chain_id: u64, job: Discovery) -> Self {
        Self {
            chain_id,
            running: job.running,
            total: job.total,
            probed: job.probed,
            found: job
                .found
                .into_iter()
                .map(|(node, added)| DiscoveredNodeResponse::new(node, added))
                .collect(),
            error: job.error,
            started_at: stamp(job.started_at),
        }
    }
}

use time::OffsetDateTime;

use crate::registry::SharedTeam;

use domain::{
    account::{
        CanvasAccess, CanvasId, CanvasOpening, CanvasTitle, CanvasVersionId, CaseId, DisplayName,
        Email, LabelId, LabelValue, LabelVersionId, LinkId, Owner, RpcNodeId, ShareAccess, TeamId,
        TeamName, TeamRole, UserId, VersionKind, canvas_access,
    },
    eth::{EthAddress, SourceKind},
    registry::Scope,
};

#[derive(Clone, Debug)]
pub struct User {
    pub id: UserId,
    pub email: Email,
    pub name: DisplayName,
    pub created_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub struct Credentials {
    pub user: User,
    pub password_hash: String,
}

#[derive(Clone, Debug)]
pub struct Team {
    pub id: TeamId,
    pub name: TeamName,
    pub created_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub struct Membership {
    pub team: Team,
    pub role: TeamRole,
    pub members: usize,
}

#[derive(Clone, Debug)]
pub struct Member {
    pub user: User,
    pub role: TeamRole,
    pub joined_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub struct CanvasSummary {
    pub id: CanvasId,
    pub owner: Owner,
    pub title: CanvasTitle,
    pub chain_id: u64,
    pub version: i64,
    pub opening: CanvasOpening,
    pub case: Option<CaseId>,
    pub created_by: UserId,
    pub updated_by: UserId,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub struct CanvasVersion {
    pub id: CanvasVersionId,
    pub canvas: CanvasId,
    pub kind: VersionKind,
    pub label: String,
    pub chain_id: u64,
    pub canvas_version: i64,
    pub created_by: UserId,
    pub author: String,
    pub created_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub enum Opened {
    Head,
    Version(CanvasVersion),
}

#[derive(Clone, Debug)]
pub struct Canvas {
    pub summary: CanvasSummary,
    pub document: serde_json::Value,
}

#[derive(Clone, Debug)]
pub struct CanvasRecord {
    pub summary: CanvasSummary,
    pub team_name: Option<String>,
    pub team_role: Option<TeamRole>,
    pub share: Option<ShareAccess>,
    pub case_guest: Option<ShareAccess>,
    pub frozen: bool,
}

impl CanvasRecord {
    pub fn access(&self, viewer: UserId) -> Option<CanvasAccess> {
        canvas_access(
            viewer,
            self.summary.owner,
            self.team_role,
            self.share.max(self.case_guest),
        )
    }

    pub fn case_access(&self, viewer: UserId) -> Option<CanvasAccess> {
        canvas_access(viewer, self.summary.owner, self.team_role, self.case_guest)
    }

    pub fn settled(&self, access: CanvasAccess) -> CanvasAccess {
        if self.frozen {
            CanvasAccess::View
        } else {
            access
        }
    }
}

#[derive(Clone, Debug)]
pub struct VisibleCanvas {
    pub summary: CanvasSummary,
    pub team_name: Option<String>,
    pub access: CanvasAccess,
    pub frozen: bool,
    pub outside: bool,
}

#[derive(Clone, Debug)]
pub struct CanvasShare {
    pub user: User,
    pub access: ShareAccess,
    pub created_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub struct PublicLink {
    pub id: LinkId,
    pub canvas: CanvasId,
    pub created_by: UserId,
    pub created_at: OffsetDateTime,
    pub revoked_at: Option<OffsetDateTime>,
}

#[derive(Clone, Debug)]
pub struct LabelMark {
    pub chain_id: u64,
    pub address: EthAddress,
    pub value: String,
    pub hidden: bool,
    pub main: bool,
    pub confidence: Option<u8>,
    pub evidence: Option<String>,
}

#[derive(Clone, Debug)]
pub struct LabelMarkVersion {
    pub id: LabelVersionId,
    pub confidence: Option<u8>,
    pub evidence: Option<String>,
    pub changed_by_name: String,
    pub created_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub struct UserLabel {
    pub id: LabelId,
    pub scope: Scope,
    pub team_name: Option<String>,
    pub shared_with: Vec<SharedTeam>,
    pub chain_id: u64,
    pub address: EthAddress,
    pub value: LabelValue,
    pub note: String,
    pub source: LabelSource,
    pub created_by: UserId,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelSource {
    pub kind: SourceKind,
    pub name: String,
    pub reference: String,
    pub confidence: u8,
    pub evidence: String,
}

#[derive(Clone, Debug)]
pub struct LabelVersion {
    pub id: LabelVersionId,
    pub label: LabelId,
    pub value: LabelValue,
    pub note: String,
    pub source: LabelSource,
    pub changed_by: UserId,
    pub changed_by_name: String,
    pub created_at: OffsetDateTime,
}

#[derive(Clone, PartialEq, Eq)]
pub struct RpcHeader {
    pub name: String,
    pub value: String,
}

impl std::fmt::Debug for RpcHeader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RpcHeader")
            .field("name", &self.name)
            .field("value", &"…")
            .finish()
    }
}

#[derive(Clone, Debug)]
pub struct SharedRpcNode {
    pub id: RpcNodeId,
    pub chain_id: u64,
    pub url: String,
    pub headers: Vec<RpcHeader>,
    pub enabled: bool,
    pub source: String,
    pub created_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub struct DiscoveredNode {
    pub url: String,
    pub latency_ms: u64,
    pub head: u64,
    pub lagging: bool,
}

#[derive(Clone, Debug)]
pub struct DiscoverStep {
    pub total: usize,
    pub probed: usize,
    pub found: Option<DiscoveredNode>,
}

#[derive(Clone, Debug)]
pub struct Discovery {
    pub running: bool,
    pub total: usize,
    pub probed: usize,
    pub found: Vec<(DiscoveredNode, bool)>,
    pub error: Option<String>,
    pub started_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub struct RpcNode {
    pub id: RpcNodeId,
    pub user_id: UserId,
    pub chain_id: u64,
    pub url: String,
    pub headers: Vec<RpcHeader>,
    pub enabled: bool,
    pub created_at: OffsetDateTime,
}

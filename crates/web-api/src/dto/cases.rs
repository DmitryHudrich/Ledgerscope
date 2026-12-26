use application::account::{
    Comment, CommentVersion, LogEntry, Preview, SharedAddress, VisibleCase,
};
use domain::account::{CasePriority, CaseStatus, CheckState};
use serde::{Deserialize, Deserializer, Serialize};
use time::{
    Date, OffsetDateTime,
    format_description::well_known::{Iso8601, Rfc3339},
};
use utoipa::ToSchema;

use crate::{
    dto::account::{OwnerDto, OwnerResponse},
    routes::ApiError,
};

fn stamp(at: OffsetDateTime) -> String {
    at.format(&Rfc3339).unwrap_or_default()
}

fn given<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

macro_rules! word {
    ($dto:ident, $domain:ident, $($variant:ident),+) => {
        #[derive(Debug, Clone, Copy, Deserialize, Serialize, ToSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum $dto {
            $($variant),+
        }

        impl From<$dto> for $domain {
            fn from(dto: $dto) -> Self {
                match dto {
                    $($dto::$variant => Self::$variant),+
                }
            }
        }

        impl From<$domain> for $dto {
            fn from(value: $domain) -> Self {
                match value {
                    $($domain::$variant => Self::$variant),+
                }
            }
        }
    };
}

word!(CaseStatusDto, CaseStatus, New, Active, Paused, Closed);
word!(CasePriorityDto, CasePriority, Low, Normal, High);
word!(CheckStateDto, CheckState, Open, Resolved);

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateCaseRequest {
    pub owner: OwnerDto,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub priority: Option<CasePriorityDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateCaseRequest {
    pub version: i64,
    pub title: Option<String>,
    pub description: Option<String>,
    pub status: Option<CaseStatusDto>,
    pub priority: Option<CasePriorityDto>,
    pub resolution: Option<String>,
    #[serde(default, deserialize_with = "given")]
    #[schema(value_type = Option<String>)]
    pub assignee_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "given")]
    #[schema(value_type = Option<String>, example = "2027-01-31")]
    pub due_on: Option<Option<String>>,
}

pub fn parse_day(raw: &str) -> Result<Date, ApiError> {
    Date::parse(raw, &Iso8601::DATE)
        .map_err(|_| ApiError::bad_request(format!("{raw} is not a date like 2027-01-31")))
}

#[derive(Serialize, ToSchema)]
pub struct CaseResponse {
    id: String,
    number: i64,
    owner: OwnerResponse,
    access: &'static str,
    guest: bool,
    title: String,
    description: String,
    status: CaseStatusDto,
    priority: CasePriorityDto,
    resolution: String,
    assignee_id: Option<String>,
    assignee_name: Option<String>,
    due_on: Option<String>,
    version: i64,
    canvases: i64,
    open_checks: i64,
    created_at: String,
    updated_at: String,
    closed_at: Option<String>,
}

impl From<&VisibleCase> for CaseResponse {
    fn from(visible: &VisibleCase) -> Self {
        let record = &visible.record;
        let case = &record.case;
        Self {
            id: case.id.to_string(),
            number: case.number,
            owner: OwnerResponse::new(case.owner, record.team_name.clone()),
            access: visible.access.as_str(),
            guest: visible.guest,
            title: case.title.clone(),
            description: case.description.clone(),
            status: case.status.into(),
            priority: case.priority.into(),
            resolution: case.resolution.clone(),
            assignee_id: case.assignee.map(|user| user.to_string()),
            assignee_name: record.assignee_name.clone(),
            due_on: case.due_on.and_then(|day| day.format(&Iso8601::DATE).ok()),
            version: case.version,
            canvases: record.canvases,
            open_checks: record.open_checks,
            created_at: stamp(case.created_at),
            updated_at: stamp(case.updated_at),
            closed_at: case.closed_at.map(stamp),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateCommentRequest {
    pub body: String,
    #[serde(default)]
    pub check: bool,
    pub canvas_id: Option<String>,
    pub chain_id: Option<u64>,
    pub address: Option<String>,
    pub tx_hash: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateCommentRequest {
    pub body: Option<String>,
    #[serde(default, deserialize_with = "given")]
    #[schema(value_type = Option<CheckStateDto>)]
    pub check: Option<Option<CheckStateDto>>,
}

#[derive(Serialize, ToSchema)]
pub struct CommentResponse {
    id: String,
    canvas_id: Option<String>,
    chain_id: Option<u64>,
    address: Option<String>,
    tx_hash: Option<String>,
    body: String,
    check: Option<CheckStateDto>,
    resolved_by: Option<String>,
    resolved_at: Option<String>,
    author_id: String,
    author_name: String,
    created_at: String,
    edited_at: Option<String>,
}

impl From<&Comment> for CommentResponse {
    fn from(comment: &Comment) -> Self {
        let target = &comment.target;
        Self {
            id: comment.id.to_string(),
            canvas_id: target.canvas.map(|canvas| canvas.to_string()),
            chain_id: target.chain_id,
            address: target.address.map(|address| address.to_string()),
            tx_hash: target
                .tx_hash
                .map(|hash| alloy_primitives::B256::from(hash).to_string()),
            body: comment.body.clone(),
            check: comment.check.map(Into::into),
            resolved_by: comment.resolved_by.clone(),
            resolved_at: comment.resolved_at.map(stamp),
            author_id: comment.author.to_string(),
            author_name: comment.author_name.clone(),
            created_at: stamp(comment.created_at),
            edited_at: comment.edited_at.map(stamp),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct CommentVersionResponse {
    body: String,
    replaced_at: String,
}

impl From<&CommentVersion> for CommentVersionResponse {
    fn from(version: &CommentVersion) -> Self {
        Self {
            body: version.body.clone(),
            replaced_at: stamp(version.replaced_at),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct SharedAddressResponse {
    address: String,
    canvas_ids: Vec<String>,
}

impl From<&SharedAddress> for SharedAddressResponse {
    fn from(shared: &SharedAddress) -> Self {
        Self {
            address: shared.address.clone(),
            canvas_ids: shared.canvases.iter().map(ToString::to_string).collect(),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct LogEntryResponse {
    id: i64,
    at: String,
    actor_id: String,
    actor_name: String,
    #[schema(example = "agent")]
    via: String,
    via_name: Option<String>,
    #[schema(example = "case.update")]
    action: String,
    subject_kind: Option<String>,
    subject_id: Option<String>,
    title: Option<String>,
    #[schema(value_type = Object)]
    details: serde_json::Value,
    case_id: Option<String>,
    canvas_id: Option<String>,
}

impl From<&LogEntry> for LogEntryResponse {
    fn from(entry: &LogEntry) -> Self {
        Self {
            id: entry.id,
            at: stamp(entry.at),
            actor_id: entry.actor.to_string(),
            actor_name: entry.actor_name.clone(),
            via: entry.via.clone(),
            via_name: entry.via_name.clone(),
            action: entry.action.clone(),
            subject_kind: entry.subject_kind.clone(),
            subject_id: entry.subject_id.clone(),
            title: entry.title.clone(),
            details: entry.details.clone(),
            case_id: entry.case.map(|case| case.to_string()),
            canvas_id: entry.canvas.map(|canvas| canvas.to_string()),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct PreviewResponse {
    canvas_id: String,
    nodes: usize,
    points: Vec<[u16; 2]>,
    lines: Vec<[usize; 2]>,
}

impl From<&Preview> for PreviewResponse {
    fn from(preview: &Preview) -> Self {
        Self {
            canvas_id: preview.canvas.to_string(),
            nodes: preview.nodes,
            points: preview.points.iter().map(|(x, y)| [*x, *y]).collect(),
            lines: preview
                .lines
                .iter()
                .map(|(from, to)| [*from, *to])
                .collect(),
        }
    }
}

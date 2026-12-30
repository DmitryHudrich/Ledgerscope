use std::{collections::BTreeMap, io};

use domain::account::{CanvasId, CaseId, LabelId, Owner, TeamId, UserId};
use serde_json::Value;
use time::OffsetDateTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SubjectKind {
    Canvas,
    Team,
    Case,
    Comment,
    Label,
    Entity,
    Attribution,
    Fact,
    Relation,
    Cluster,
    User,
}

impl SubjectKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Canvas => "canvas",
            Self::Team => "team",
            Self::Case => "case",
            Self::Comment => "comment",
            Self::Label => "label",
            Self::Entity => "entity",
            Self::Attribution => "attribution",
            Self::Fact => "fact",
            Self::Relation => "relation",
            Self::Cluster => "cluster",
            Self::User => "user",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub owner: Option<Owner>,
    pub canvas: Option<CanvasId>,
    pub case: Option<CaseId>,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub title: String,
    pub place: Place,
    pub fields: BTreeMap<String, Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActorVia {
    Session,
    Key,
    Agent,
}

impl ActorVia {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Key => "key",
            Self::Agent => "agent",
        }
    }
}

#[derive(Clone, Debug)]
pub struct NewEntry {
    pub actor: UserId,
    pub actor_name: String,
    pub via: ActorVia,
    pub via_name: Option<String>,
    pub action: String,
    pub subject: Option<(SubjectKind, String)>,
    pub title: Option<String>,
    pub details: Value,
    pub place: Place,
}

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub id: i64,
    pub at: OffsetDateTime,
    pub actor: UserId,
    pub actor_name: String,
    pub via: String,
    pub via_name: Option<String>,
    pub action: String,
    pub subject_kind: Option<String>,
    pub subject_id: Option<String>,
    pub title: Option<String>,
    pub details: Value,
    pub case: Option<CaseId>,
    pub canvas: Option<CanvasId>,
}

#[derive(Clone, Copy, Debug)]
pub struct JournalPage {
    pub before: Option<i64>,
    pub limit: i64,
}

#[async_trait::async_trait]
pub trait JournalStore: Send + Sync {
    async fn snapshot(&self, kind: SubjectKind, id: &str) -> Result<Option<Snapshot>, io::Error>;

    async fn canvas_place(&self, canvas: CanvasId) -> Result<Option<Place>, io::Error>;

    async fn label_places(&self, labels: &[LabelId]) -> Result<Vec<(LabelId, Place)>, io::Error>;

    async fn member_role(&self, team: TeamId, user: UserId) -> Result<Option<String>, io::Error>;

    async fn append(&self, entries: &[NewEntry]) -> Result<(), io::Error>;

    async fn of_case(&self, case: CaseId, page: JournalPage) -> Result<Vec<LogEntry>, io::Error>;

    async fn of_team(&self, team: TeamId, page: JournalPage) -> Result<Vec<LogEntry>, io::Error>;

    async fn of_actor(&self, actor: UserId, page: JournalPage) -> Result<Vec<LogEntry>, io::Error>;
}

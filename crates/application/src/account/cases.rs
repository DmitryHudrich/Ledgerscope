use std::{collections::BTreeMap, io, sync::Arc};

use domain::{
    account::{
        CanvasAccess, CanvasId, CaseId, CasePriority, CaseStatus, CheckState, CommentId, Email,
        Owner, ShareAccess, TeamId, TeamRole, UserId, bounded_text, canvas_access,
    },
    eth::EthAddress,
};
use time::{Date, OffsetDateTime};

use crate::account::{
    AccountError, CanvasRecord, CanvasStore, StoreError, TeamStore, User, UserStore, VisibleCanvas,
    canvases::visible,
    journal::{JournalPage, JournalStore, LogEntry},
};

const MAX_TITLE: usize = 160;
const MAX_TEXT: usize = 10_000;
const MAX_SHARED_ADDRESSES: usize = 500;

#[derive(Clone, Debug)]
pub struct Case {
    pub id: CaseId,
    pub number: i64,
    pub owner: Owner,
    pub title: String,
    pub description: String,
    pub status: CaseStatus,
    pub priority: CasePriority,
    pub resolution: String,
    pub assignee: Option<UserId>,
    pub due_on: Option<Date>,
    pub version: i64,
    pub created_by: UserId,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub closed_at: Option<OffsetDateTime>,
}

#[derive(Clone, Debug)]
pub struct CaseRecord {
    pub case: Case,
    pub team_name: Option<String>,
    pub team_role: Option<TeamRole>,
    pub guest: Option<ShareAccess>,
    pub assignee_name: Option<String>,
    pub canvases: i64,
    pub open_checks: i64,
}

#[derive(Clone, Debug)]
pub struct VisibleCase {
    pub record: CaseRecord,
    pub access: CanvasAccess,
    pub guest: bool,
}

impl VisibleCase {
    fn insider(&self) -> Result<(), AccountError> {
        if self.guest {
            return Err(AccountError::forbidden("guests of a case cannot do this"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct CaseGuest {
    pub user: User,
    pub access: ShareAccess,
    pub created_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub struct NewCase {
    pub owner: Owner,
    pub title: String,
    pub description: String,
    pub priority: CasePriority,
}

#[derive(Clone, Debug, Default)]
pub struct CaseEdit {
    pub version: i64,
    pub title: Option<String>,
    pub description: Option<String>,
    pub status: Option<CaseStatus>,
    pub priority: Option<CasePriority>,
    pub resolution: Option<String>,
    pub assignee: Option<Option<UserId>>,
    pub due_on: Option<Option<Date>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommentTarget {
    pub canvas: Option<CanvasId>,
    pub chain_id: Option<u64>,
    pub address: Option<EthAddress>,
    pub tx_hash: Option<[u8; 32]>,
}

#[derive(Clone, Debug)]
pub struct Comment {
    pub id: CommentId,
    pub case: CaseId,
    pub target: CommentTarget,
    pub body: String,
    pub check: Option<CheckState>,
    pub resolved_by: Option<String>,
    pub resolved_at: Option<OffsetDateTime>,
    pub author: UserId,
    pub author_name: String,
    pub created_at: OffsetDateTime,
    pub edited_at: Option<OffsetDateTime>,
}

#[derive(Clone, Debug)]
pub struct CommentVersion {
    pub body: String,
    pub replaced_at: OffsetDateTime,
}

#[derive(Clone, Debug, Default)]
pub struct Outline {
    pub places: Vec<(String, f64, f64)>,
    pub links: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub canvas: CanvasId,
    pub nodes: usize,
    pub points: Vec<(u16, u16)>,
    pub lines: Vec<(usize, usize)>,
}

const PREVIEW_POINTS: usize = 80;
pub const PREVIEW_SPAN: u16 = 1000;

fn preview(canvas: CanvasId, outline: Outline) -> Preview {
    let places: BTreeMap<String, (f64, f64)> = outline
        .places
        .into_iter()
        .filter(|(_, x, y)| x.is_finite() && y.is_finite())
        .map(|(id, x, y)| (id.to_lowercase(), (x, y)))
        .collect();
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    let mut shown: Vec<(f64, f64)> = Vec::new();
    let mut take = |id: &str| {
        if let Some(at) = index.get(id) {
            return Some(*at);
        }
        let place = places.get(id)?;
        if shown.len() == PREVIEW_POINTS {
            return None;
        }
        shown.push(*place);
        index.insert(id.to_owned(), shown.len() - 1);
        Some(shown.len() - 1)
    };
    let mut lines = Vec::new();
    for (from, to) in outline.links {
        if let (Some(from), Some(to)) = (take(&from.to_lowercase()), take(&to.to_lowercase()))
            && from != to
            && !lines.contains(&(from, to))
        {
            lines.push((from, to));
        }
    }
    for id in places.keys() {
        take(id);
    }
    let range = |pick: fn(&(f64, f64)) -> f64| {
        shown
            .iter()
            .map(pick)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| {
                (low.min(value), high.max(value))
            })
    };
    let (left, right) = range(|place| place.0);
    let (top, bottom) = range(|place| place.1);
    let span = (right - left).max(bottom - top).max(1.0);
    let scaled = |value: f64, low: f64, high: f64| {
        let centered = (value - (low + high) / 2.0) / span + 0.5;
        (centered.clamp(0.0, 1.0) * f64::from(PREVIEW_SPAN)).round() as u16
    };
    Preview {
        canvas,
        nodes: places.len(),
        points: shown
            .iter()
            .map(|(x, y)| (scaled(*x, left, right), scaled(*y, top, bottom)))
            .collect(),
        lines,
    }
}

#[derive(Clone, Debug)]
pub struct SharedAddress {
    pub address: String,
    pub canvases: Vec<CanvasId>,
}

#[async_trait::async_trait]
pub trait CaseStore: Send + Sync {
    async fn insert_case(&self, case: &Case) -> Result<(), StoreError>;

    async fn case(&self, id: CaseId, viewer: UserId) -> Result<Option<CaseRecord>, io::Error>;

    async fn cases(&self, viewer: UserId) -> Result<Vec<CaseRecord>, io::Error>;

    async fn save_case(&self, case: &Case) -> Result<bool, StoreError>;

    async fn delete_case(&self, id: CaseId) -> Result<(), StoreError>;

    async fn case_canvases(
        &self,
        id: CaseId,
        viewer: UserId,
    ) -> Result<Vec<CanvasRecord>, io::Error>;

    async fn place_canvas(
        &self,
        canvas: CanvasId,
        case: Option<CaseId>,
    ) -> Result<bool, StoreError>;

    async fn guests(&self, id: CaseId) -> Result<Vec<CaseGuest>, io::Error>;

    async fn put_guest(
        &self,
        id: CaseId,
        user: UserId,
        access: ShareAccess,
    ) -> Result<(), io::Error>;

    async fn remove_guest(&self, id: CaseId, user: UserId) -> Result<bool, io::Error>;

    async fn shared_addresses(
        &self,
        id: CaseId,
        limit: usize,
    ) -> Result<Vec<SharedAddress>, io::Error>;

    async fn outlines(&self, id: CaseId) -> Result<Vec<(CanvasId, Outline)>, io::Error>;

    async fn comments(&self, id: CaseId) -> Result<Vec<Comment>, io::Error>;

    async fn comment(&self, id: CommentId) -> Result<Option<Comment>, io::Error>;

    async fn insert_comment(&self, comment: &Comment) -> Result<(), StoreError>;

    async fn rewrite_comment(&self, id: CommentId, body: &str) -> Result<(), StoreError>;

    async fn settle_comment(
        &self,
        id: CommentId,
        check: Option<CheckState>,
        by: UserId,
    ) -> Result<(), StoreError>;

    async fn delete_comment(&self, id: CommentId) -> Result<(), StoreError>;

    async fn comment_versions(&self, id: CommentId) -> Result<Vec<CommentVersion>, io::Error>;
}

fn long_text(field: &'static str, raw: &str, required: bool) -> Result<String, AccountError> {
    let text = raw.replace("\r\n", "\n");
    let text = text.trim();
    if required && text.is_empty() {
        return Err(AccountError::invalid(format!("{field} must not be empty")));
    }
    if text.chars().count() > MAX_TEXT {
        return Err(AccountError::invalid(format!(
            "{field} must be at most {MAX_TEXT} characters"
        )));
    }
    if text
        .chars()
        .any(|symbol| symbol.is_control() && !matches!(symbol, '\n' | '\t'))
    {
        return Err(AccountError::invalid(format!(
            "{field} must not hold control characters"
        )));
    }
    Ok(text.to_owned())
}

pub struct CaseService {
    cases: Arc<dyn CaseStore>,
    canvases: Arc<dyn CanvasStore>,
    teams: Arc<dyn TeamStore>,
    users: Arc<dyn UserStore>,
    journal: Arc<dyn JournalStore>,
}

impl CaseService {
    pub fn new(
        cases: Arc<dyn CaseStore>,
        canvases: Arc<dyn CanvasStore>,
        teams: Arc<dyn TeamStore>,
        users: Arc<dyn UserStore>,
        journal: Arc<dyn JournalStore>,
    ) -> Self {
        Self {
            cases,
            canvases,
            teams,
            users,
            journal,
        }
    }

    fn visible(viewer: UserId, record: CaseRecord) -> Option<VisibleCase> {
        let own = canvas_access(viewer, record.case.owner, record.team_role, None);
        let access = own.max(record.guest.map(CanvasAccess::from))?;
        Some(VisibleCase {
            guest: own.is_none(),
            record,
            access,
        })
    }

    pub async fn open(&self, actor: &User, id: CaseId) -> Result<VisibleCase, AccountError> {
        self.cases
            .case(id, actor.id)
            .await?
            .and_then(|record| Self::visible(actor.id, record))
            .ok_or(AccountError::NotFound("case"))
    }

    async fn working(
        &self,
        actor: &User,
        id: CaseId,
        needed: CanvasAccess,
    ) -> Result<VisibleCase, AccountError> {
        let case = self.open(actor, id).await?;
        if case.access < needed {
            return Err(AccountError::forbidden("your role in this case is too low"));
        }
        if case.record.case.status == CaseStatus::Closed {
            return Err(AccountError::Conflict(
                "the case is closed, open it again first".to_owned(),
            ));
        }
        Ok(case)
    }

    pub async fn list(&self, actor: &User) -> Result<Vec<VisibleCase>, AccountError> {
        Ok(self
            .cases
            .cases(actor.id)
            .await?
            .into_iter()
            .filter_map(|record| Self::visible(actor.id, record))
            .collect())
    }

    pub async fn create(&self, actor: &User, new: NewCase) -> Result<VisibleCase, AccountError> {
        match new.owner {
            Owner::User(user) if user == actor.id => {}
            Owner::User(_) => {
                return Err(AccountError::forbidden("a personal case is only your own"));
            }
            Owner::Team(team) => {
                let role = self
                    .teams
                    .membership(team, actor.id)
                    .await?
                    .ok_or(AccountError::NotFound("team"))?
                    .role;
                if !role.can_edit() {
                    return Err(AccountError::forbidden("team viewers cannot create cases"));
                }
            }
        }
        let now = OffsetDateTime::now_utc();
        let case = Case {
            id: CaseId::new(),
            number: 0,
            owner: new.owner,
            title: bounded_text("title", &new.title, 1, MAX_TITLE)?,
            description: long_text("description", &new.description, false)?,
            status: CaseStatus::New,
            priority: new.priority,
            resolution: String::new(),
            assignee: Some(actor.id),
            due_on: None,
            version: 1,
            created_by: actor.id,
            created_at: now,
            updated_at: now,
            closed_at: None,
        };
        self.cases.insert_case(&case).await?;
        self.open(actor, case.id).await
    }

    pub async fn update(
        &self,
        actor: &User,
        id: CaseId,
        edit: CaseEdit,
    ) -> Result<VisibleCase, AccountError> {
        let found = self.open(actor, id).await?;
        found.insider()?;
        if !found.access.can_edit() {
            return Err(AccountError::forbidden("your role in this case is too low"));
        }
        let mut case = found.record.case;
        if case.version != edit.version {
            return Err(AccountError::Conflict(
                "someone changed the case meanwhile, reload it".to_owned(),
            ));
        }
        let was = case.status;
        let status = edit.status.unwrap_or(was);
        let crosses = (was == CaseStatus::Closed) != (status == CaseStatus::Closed);
        if crosses && !found.access.can_manage() {
            return Err(AccountError::forbidden(
                "only the owner and team admins close and reopen cases",
            ));
        }
        if was == CaseStatus::Closed && status == CaseStatus::Closed {
            return Err(AccountError::Conflict(
                "the case is closed, open it again first".to_owned(),
            ));
        }
        if let Some(title) = edit.title {
            case.title = bounded_text("title", &title, 1, MAX_TITLE)?;
        }
        if let Some(description) = edit.description {
            case.description = long_text("description", &description, false)?;
        }
        if let Some(resolution) = edit.resolution {
            case.resolution = long_text("resolution", &resolution, false)?;
        }
        if let Some(priority) = edit.priority {
            case.priority = priority;
        }
        if let Some(due_on) = edit.due_on {
            case.due_on = due_on;
        }
        if let Some(assignee) = edit.assignee {
            if let Some(user) = assignee {
                self.may_be_assigned(case.owner, user).await?;
            }
            case.assignee = assignee;
        }
        let now = OffsetDateTime::now_utc();
        if status == CaseStatus::Closed {
            if case.resolution.is_empty() {
                return Err(AccountError::invalid(
                    "write the outcome before closing the case",
                ));
            }
            case.closed_at = Some(now);
        } else {
            case.closed_at = None;
        }
        case.status = status;
        case.updated_at = now;
        if !self.cases.save_case(&case).await? {
            return Err(AccountError::Conflict(
                "someone changed the case meanwhile, reload it".to_owned(),
            ));
        }
        self.open(actor, id).await
    }

    async fn may_be_assigned(&self, owner: Owner, user: UserId) -> Result<(), AccountError> {
        let allowed = match owner {
            Owner::User(own) => own == user,
            Owner::Team(team) => self.teams.membership(team, user).await?.is_some(),
        };
        if allowed {
            Ok(())
        } else {
            Err(AccountError::invalid("only a team member can be assigned"))
        }
    }

    pub async fn delete(&self, actor: &User, id: CaseId) -> Result<(), AccountError> {
        if !self.open(actor, id).await?.access.can_manage() {
            return Err(AccountError::forbidden(
                "only the owner and team admins delete cases",
            ));
        }
        Ok(self.cases.delete_case(id).await?)
    }

    pub async fn canvases(
        &self,
        actor: &User,
        id: CaseId,
    ) -> Result<Vec<VisibleCanvas>, AccountError> {
        self.open(actor, id).await?;
        Ok(self
            .cases
            .case_canvases(id, actor.id)
            .await?
            .into_iter()
            .filter_map(|record| visible(actor.id, record))
            .collect())
    }

    pub async fn guests(&self, actor: &User, id: CaseId) -> Result<Vec<CaseGuest>, AccountError> {
        self.open(actor, id).await?.insider()?;
        Ok(self.cases.guests(id).await?)
    }

    pub async fn invite(
        &self,
        actor: &User,
        id: CaseId,
        email: &str,
        access: ShareAccess,
    ) -> Result<CaseGuest, AccountError> {
        let case = self.managed(actor, id).await?;
        let user = self
            .users
            .by_email(&Email::parse(email)?)
            .await?
            .ok_or(AccountError::NotFound("user with this email"))?;
        let inside = match case.record.case.owner {
            Owner::User(owner) => owner == user.id,
            Owner::Team(team) => self.teams.membership(team, user.id).await?.is_some(),
        };
        if inside {
            return Err(AccountError::invalid(
                "this person already works in the space of the case",
            ));
        }
        self.cases.put_guest(id, user.id, access).await?;
        Ok(CaseGuest {
            user,
            access,
            created_at: OffsetDateTime::now_utc(),
        })
    }

    pub async fn dismiss(
        &self,
        actor: &User,
        id: CaseId,
        user: UserId,
    ) -> Result<(), AccountError> {
        if user != actor.id {
            self.managed(actor, id).await?;
        }
        if !self.cases.remove_guest(id, user).await? {
            return Err(AccountError::NotFound("guest"));
        }
        Ok(())
    }

    async fn managed(&self, actor: &User, id: CaseId) -> Result<VisibleCase, AccountError> {
        let case = self.open(actor, id).await?;
        if !case.access.can_manage() {
            return Err(AccountError::forbidden(
                "only the owner and team admins invite guests",
            ));
        }
        Ok(case)
    }

    pub async fn attach(
        &self,
        actor: &User,
        id: CaseId,
        canvas: CanvasId,
    ) -> Result<(), AccountError> {
        let case = self.working(actor, id, CanvasAccess::Edit).await?;
        case.insider()?;
        let record = self.canvas_to_move(actor, canvas).await?;
        if record.summary.owner != case.record.case.owner {
            return Err(AccountError::Conflict(
                "the canvas and the case must belong to the same person or team".to_owned(),
            ));
        }
        if record.summary.case.is_some_and(|current| current != id) {
            return Err(AccountError::Conflict(
                "the canvas is already in another case".to_owned(),
            ));
        }
        self.place(canvas, Some(id)).await
    }

    pub async fn detach(
        &self,
        actor: &User,
        id: CaseId,
        canvas: CanvasId,
    ) -> Result<(), AccountError> {
        self.working(actor, id, CanvasAccess::Edit)
            .await?
            .insider()?;
        let record = self.canvas_to_move(actor, canvas).await?;
        if record.summary.case != Some(id) {
            return Err(AccountError::NotFound("canvas in this case"));
        }
        self.place(canvas, None).await
    }

    async fn place(&self, canvas: CanvasId, case: Option<CaseId>) -> Result<(), AccountError> {
        if self.cases.place_canvas(canvas, case).await? {
            Ok(())
        } else {
            Err(AccountError::Conflict(
                "the canvas changed meanwhile, reload it".to_owned(),
            ))
        }
    }

    async fn canvas_to_move(
        &self,
        actor: &User,
        canvas: CanvasId,
    ) -> Result<CanvasRecord, AccountError> {
        let record = self
            .canvases
            .record(canvas, actor.id)
            .await?
            .ok_or(AccountError::NotFound("canvas"))?;
        let access = record
            .access(actor.id)
            .ok_or(AccountError::NotFound("canvas"))?;
        if !access.can_edit() {
            return Err(AccountError::forbidden("the canvas is read-only to you"));
        }
        Ok(record)
    }

    pub async fn shared_addresses(
        &self,
        actor: &User,
        id: CaseId,
    ) -> Result<Vec<SharedAddress>, AccountError> {
        self.open(actor, id).await?;
        Ok(self
            .cases
            .shared_addresses(id, MAX_SHARED_ADDRESSES)
            .await?)
    }

    pub async fn previews(&self, actor: &User, id: CaseId) -> Result<Vec<Preview>, AccountError> {
        self.open(actor, id).await?;
        Ok(self
            .cases
            .outlines(id)
            .await?
            .into_iter()
            .map(|(canvas, outline)| preview(canvas, outline))
            .collect())
    }

    pub async fn comments(&self, actor: &User, id: CaseId) -> Result<Vec<Comment>, AccountError> {
        self.open(actor, id).await?;
        Ok(self.cases.comments(id).await?)
    }

    pub async fn add_comment(
        &self,
        actor: &User,
        id: CaseId,
        target: CommentTarget,
        body: &str,
        check: bool,
    ) -> Result<Comment, AccountError> {
        self.working(actor, id, CanvasAccess::View).await?;
        if target.address.is_some() && target.tx_hash.is_some() {
            return Err(AccountError::invalid(
                "a comment points at an address or a transaction, not both",
            ));
        }
        if (target.address.is_some() || target.tx_hash.is_some()) && target.chain_id.is_none() {
            return Err(AccountError::invalid("tell the chain of the address"));
        }
        if let Some(canvas) = target.canvas {
            let record = self
                .canvases
                .record(canvas, actor.id)
                .await?
                .filter(|record| record.summary.case == Some(id));
            if record.is_none() {
                return Err(AccountError::NotFound("canvas in this case"));
            }
        }
        let comment = Comment {
            id: CommentId::new(),
            case: id,
            target,
            body: long_text("comment", body, true)?,
            check: check.then_some(CheckState::Open),
            resolved_by: None,
            resolved_at: None,
            author: actor.id,
            author_name: actor.name.as_str().to_owned(),
            created_at: OffsetDateTime::now_utc(),
            edited_at: None,
        };
        self.cases.insert_comment(&comment).await?;
        Ok(comment)
    }

    async fn comment_in(&self, id: CaseId, comment: CommentId) -> Result<Comment, AccountError> {
        self.cases
            .comment(comment)
            .await?
            .filter(|found| found.case == id)
            .ok_or(AccountError::NotFound("comment"))
    }

    pub async fn change_comment(
        &self,
        actor: &User,
        id: CaseId,
        comment: CommentId,
        body: Option<&str>,
        check: Option<Option<CheckState>>,
    ) -> Result<Comment, AccountError> {
        let case = self.working(actor, id, CanvasAccess::View).await?;
        let found = self.comment_in(id, comment).await?;
        let own = found.author == actor.id;
        if body.is_some() && !own {
            return Err(AccountError::forbidden("only the author edits a comment"));
        }
        if check.is_some() && !own && !case.access.can_edit() {
            return Err(AccountError::forbidden("your role in this case is too low"));
        }
        if let Some(body) = body {
            let body = long_text("comment", body, true)?;
            if body != found.body {
                self.cases.rewrite_comment(comment, &body).await?;
            }
        }
        if let Some(check) = check
            && check != found.check
        {
            self.cases.settle_comment(comment, check, actor.id).await?;
        }
        self.comment_in(id, comment).await
    }

    pub async fn delete_comment(
        &self,
        actor: &User,
        id: CaseId,
        comment: CommentId,
    ) -> Result<(), AccountError> {
        let case = self.working(actor, id, CanvasAccess::View).await?;
        let found = self.comment_in(id, comment).await?;
        if found.author != actor.id && !case.access.can_manage() {
            return Err(AccountError::forbidden(
                "only the author and team admins delete a comment",
            ));
        }
        Ok(self.cases.delete_comment(comment).await?)
    }

    pub async fn comment_versions(
        &self,
        actor: &User,
        id: CaseId,
        comment: CommentId,
    ) -> Result<Vec<CommentVersion>, AccountError> {
        self.open(actor, id).await?;
        self.comment_in(id, comment).await?;
        Ok(self.cases.comment_versions(comment).await?)
    }

    pub async fn log(
        &self,
        actor: &User,
        id: CaseId,
        page: JournalPage,
    ) -> Result<Vec<LogEntry>, AccountError> {
        self.open(actor, id).await?.insider()?;
        Ok(self.journal.of_case(id, page).await?)
    }

    pub async fn team_log(
        &self,
        actor: &User,
        team: TeamId,
        page: JournalPage,
    ) -> Result<Vec<LogEntry>, AccountError> {
        let role = self
            .teams
            .membership(team, actor.id)
            .await?
            .ok_or(AccountError::NotFound("team"))?
            .role;
        if !role.can_manage() {
            return Err(AccountError::forbidden(
                "only team owners and admins read the team log",
            ));
        }
        Ok(self.journal.of_team(team, page).await?)
    }

    pub async fn own_log(
        &self,
        actor: &User,
        page: JournalPage,
    ) -> Result<Vec<LogEntry>, AccountError> {
        Ok(self.journal.of_actor(actor.id, page).await?)
    }
}

pub fn changes(
    before: &BTreeMap<String, serde_json::Value>,
    after: &BTreeMap<String, serde_json::Value>,
) -> serde_json::Map<String, serde_json::Value> {
    before
        .iter()
        .filter_map(|(key, old)| {
            let new = after.get(key)?;
            (new != old).then(|| (key.clone(), serde_json::json!([old, new])))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_keeps_the_shape_and_drops_what_has_no_place() {
        let outline = Outline {
            places: vec![
                ("0xA".to_owned(), -100.0, 0.0),
                ("0xb".to_owned(), 100.0, 100.0),
                ("0xc".to_owned(), f64::NAN, 0.0),
            ],
            links: vec![
                ("0xa".to_owned(), "0xB".to_owned()),
                ("0xa".to_owned(), "0xb".to_owned()),
                ("0xa".to_owned(), "0xmissing".to_owned()),
            ],
        };
        let shown = preview(CanvasId::new(), outline);
        assert_eq!(shown.nodes, 2);
        assert_eq!(shown.points, [(0, 250), (1000, 750)]);
        assert_eq!(shown.lines, [(0, 1)]);
    }

    #[test]
    fn a_preview_is_bounded_and_survives_an_empty_canvas() {
        let places = (0..500)
            .map(|at| (format!("0x{at}"), f64::from(at), 0.0))
            .collect();
        let shown = preview(
            CanvasId::new(),
            Outline {
                places,
                links: Vec::new(),
            },
        );
        assert_eq!((shown.nodes, shown.points.len()), (500, PREVIEW_POINTS));
        assert!(
            preview(CanvasId::new(), Outline::default())
                .points
                .is_empty()
        );
    }
}

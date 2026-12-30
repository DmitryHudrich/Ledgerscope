use std::io;

use application::registry::{SharedTeam, Visibility};
use domain::{
    account::{CanvasId, CaseId, Owner, TeamId, UserId},
    registry::Scope,
};
use serde_json::Value;
use sqlx::postgres::PgRow;
use uuid::Uuid;

use crate::pg::{RowExt, corrupt};

pub(crate) fn seen(alias: &str, user: usize, groups: usize) -> String {
    format!(
        "(({alias}.owner_user_id is null and {alias}.owner_team_id is null \
         and {alias}.canvas_id is null and {alias}.case_id is null) \
         or {alias}.owner_user_id = ${user} or {alias}.owner_team_id = any(${groups}) \
         or {alias}.canvas_id = any(${groups}) or {alias}.case_id = any(${groups}))"
    )
}

pub(crate) fn seen_shared(alias: &str, user: usize, groups: usize) -> String {
    format!(
        "({} or {alias}.shared_team_ids && ${groups})",
        seen(alias, user, groups)
    )
}

pub(crate) fn viewer_user(visible: &Visibility) -> Option<Uuid> {
    visible.user.map(|user| user.uuid())
}

pub(crate) fn viewer_teams(visible: &Visibility) -> Vec<Uuid> {
    visible
        .teams
        .iter()
        .map(TeamId::uuid)
        .chain(visible.canvas.map(|canvas| canvas.uuid()))
        .chain(visible.case.map(|case| case.uuid()))
        .collect()
}

#[derive(Clone, Copy, Default)]
pub(crate) struct ScopeColumns {
    pub user: Option<Uuid>,
    pub team: Option<Uuid>,
    pub canvas: Option<Uuid>,
    pub case: Option<Uuid>,
}

pub(crate) fn scope_columns(scope: Scope) -> ScopeColumns {
    let mut columns = ScopeColumns::default();
    match scope {
        Scope::Global => {}
        Scope::Owned(Owner::User(user)) => columns.user = Some(user.uuid()),
        Scope::Owned(Owner::Team(team)) => columns.team = Some(team.uuid()),
        Scope::Canvas(canvas) => columns.canvas = Some(canvas.uuid()),
        Scope::Case(case) => columns.case = Some(case.uuid()),
    }
    columns
}

pub(crate) fn scope_of(row: &PgRow) -> Result<Scope, io::Error> {
    let id = |column: &str| row.got::<Option<Uuid>>(column);
    match (
        id("owner_user_id")?,
        id("owner_team_id")?,
        id("canvas_id")?,
        id("case_id")?,
    ) {
        (None, None, None, None) => Ok(Scope::Global),
        (Some(user), None, None, None) => Ok(Scope::Owned(Owner::User(UserId::from_uuid(user)))),
        (None, Some(team), None, None) => Ok(Scope::Owned(Owner::Team(TeamId::from_uuid(team)))),
        (None, None, Some(canvas), None) => Ok(Scope::Canvas(CanvasId::from_uuid(canvas))),
        (None, None, None, Some(case)) => Ok(Scope::Case(CaseId::from_uuid(case))),
        _ => Err(corrupt("registry scope")),
    }
}

#[derive(serde::Deserialize)]
struct TeamJson {
    id: Uuid,
    name: String,
}

pub(crate) fn shared_teams(row: &PgRow) -> Result<Vec<SharedTeam>, io::Error> {
    let raw: Value = row.got("shared_teams")?;
    let teams: Vec<TeamJson> = serde_json::from_value(raw).map_err(|_| corrupt("shared teams"))?;
    Ok(teams
        .into_iter()
        .map(|team| SharedTeam {
            id: TeamId::from_uuid(team.id),
            name: team.name,
        })
        .collect())
}

pub(crate) fn share_ids(teams: &[SharedTeam]) -> Vec<Uuid> {
    teams.iter().map(|team| team.id.uuid()).collect()
}

pub(crate) fn owner_columns(owner: Owner) -> (Option<Uuid>, Option<Uuid>) {
    match owner {
        Owner::User(user) => (Some(user.uuid()), None),
        Owner::Team(team) => (None, Some(team.uuid())),
    }
}

pub(crate) fn owner_of(row: &PgRow) -> Result<Owner, io::Error> {
    let user: Option<Uuid> = row.got("owner_user_id")?;
    let team: Option<Uuid> = row.got("owner_team_id")?;
    match (user, team) {
        (Some(user), None) => Ok(Owner::User(UserId::from_uuid(user))),
        (None, Some(team)) => Ok(Owner::Team(TeamId::from_uuid(team))),
        _ => Err(corrupt("owner")),
    }
}

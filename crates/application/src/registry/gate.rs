use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use domain::{
    account::{CanvasAccess, CanvasId, CaseId, LabelAccess, Owner, TeamId, TeamRole, UserId},
    registry::{Scope, ScopeRights, registry_access},
};

use crate::{
    account::{
        AccountError, User,
        ports::{CanvasStore, TeamStore},
    },
    registry::model::{Actor, ScopeInput, SharedTeam, Visibility},
};

pub const MAX_SHARES: usize = 50;

pub struct Gate {
    teams: Arc<dyn TeamStore>,
    canvases: Arc<dyn CanvasStore>,
    curators: HashSet<String>,
}

impl Gate {
    pub fn new(
        teams: Arc<dyn TeamStore>,
        canvases: Arc<dyn CanvasStore>,
        curators: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            teams,
            canvases,
            curators: curators
                .into_iter()
                .map(|email| email.trim().to_lowercase())
                .filter(|email| !email.is_empty())
                .collect(),
        }
    }

    pub fn is_curator(&self, user: &User) -> bool {
        self.curators.contains(user.email.as_str())
    }

    pub async fn viewer(&self, actor: &Actor) -> Result<Viewer, AccountError> {
        let teams = self
            .teams
            .memberships(actor.user.id)
            .await?
            .into_iter()
            .map(|membership| (membership.team.id, membership.role))
            .collect();
        let record = match actor.canvas {
            Some(id) => self.canvases.record(id, actor.user.id).await?,
            None => None,
        };
        let canvas = record.as_ref().and_then(|record| {
            let access = record.access(actor.user.id)?;
            Some((record.summary.id, record.settled(access)))
        });
        let case = record.as_ref().and_then(|record| {
            let access = record.case_access(actor.user.id)?;
            Some((record.summary.case?, record.settled(access)))
        });
        Ok(Viewer {
            user: actor.user.id,
            teams,
            canvas,
            case,
            curator: self.is_curator(&actor.user),
            writes: actor.can_write(),
        })
    }

    pub async fn scoped(
        &self,
        actor: &Actor,
        input: &ScopeInput,
    ) -> Result<(Viewer, Scope), AccountError> {
        let viewer = match input {
            ScopeInput::Canvas { canvas_id } if actor.canvas != Some(*canvas_id) => {
                self.viewer(&actor.clone().on_canvas(Some(*canvas_id)))
                    .await?
            }
            _ => self.viewer(actor).await?,
        };
        let scope = viewer.scope(input)?;
        Ok((viewer, scope))
    }

    pub async fn directory(&self) -> Result<Vec<SharedTeam>, AccountError> {
        Ok(self
            .teams
            .directory()
            .await?
            .into_iter()
            .map(|team| SharedTeam {
                id: team.id,
                name: team.name.as_str().to_owned(),
            })
            .collect())
    }

    pub async fn shares(
        &self,
        scope: Scope,
        wanted: &[TeamId],
    ) -> Result<Vec<SharedTeam>, AccountError> {
        let owner_team = match scope {
            Scope::Owned(Owner::Team(team)) => Some(team),
            Scope::Owned(Owner::User(_)) => None,
            _ if wanted.is_empty() => return Ok(Vec::new()),
            _ => {
                return Err(AccountError::invalid(
                    "only personal and team records are shared with other teams",
                ));
            }
        };
        let wanted: HashSet<TeamId> = wanted
            .iter()
            .copied()
            .filter(|team| Some(*team) != owner_team)
            .collect();
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        if wanted.len() > MAX_SHARES {
            return Err(AccountError::invalid(format!(
                "a record is shared with at most {MAX_SHARES} teams"
            )));
        }
        let found: Vec<SharedTeam> = self
            .directory()
            .await?
            .into_iter()
            .filter(|team| wanted.contains(&team.id))
            .collect();
        if found.len() != wanted.len() {
            return Err(AccountError::NotFound("team"));
        }
        Ok(found)
    }
}

#[derive(Clone, Debug)]
pub struct Viewer {
    pub user: UserId,
    teams: HashMap<TeamId, TeamRole>,
    canvas: Option<(CanvasId, CanvasAccess)>,
    case: Option<(CaseId, CanvasAccess)>,
    curator: bool,
    writes: bool,
}

impl Viewer {
    pub fn visibility(&self) -> Visibility {
        let mut teams: Vec<TeamId> = self.teams.keys().copied().collect();
        teams.sort();
        Visibility {
            user: Some(self.user),
            teams,
            canvas: self.canvas.map(|(id, _)| id),
            case: self.case.map(|(id, _)| id),
        }
    }

    pub fn curator(&self) -> bool {
        self.curator
    }

    pub fn access(&self, scope: Scope) -> Option<LabelAccess> {
        let rights = ScopeRights {
            team_role: match scope {
                Scope::Owned(Owner::Team(team)) => self.teams.get(&team).copied(),
                _ => None,
            },
            canvas: match (scope, self.canvas) {
                (Scope::Canvas(wanted), Some((open, access))) if wanted == open => Some(access),
                _ => None,
            },
            case: match (scope, self.case) {
                (Scope::Case(wanted), Some((open, access))) if wanted == open => Some(access),
                _ => None,
            },
            curator: self.curator,
        };
        let access = registry_access(self.user, scope, rights)?;
        Some(if self.writes {
            access
        } else {
            LabelAccess::Read
        })
    }

    pub fn member_of(&self, team: TeamId) -> bool {
        self.teams.contains_key(&team)
    }

    pub fn access_shared(&self, scope: Scope, shared: &[TeamId]) -> Option<LabelAccess> {
        self.access(scope).or_else(|| {
            shared
                .iter()
                .any(|team| self.teams.contains_key(team))
                .then_some(LabelAccess::Read)
        })
    }

    pub fn writable_shared(&self, scope: Scope, shared: &[TeamId]) -> Result<(), AccountError> {
        if self.writes
            && self.access(scope).is_none()
            && shared.iter().any(|team| self.member_of(*team))
        {
            return Err(AccountError::forbidden(
                "this record is shared with your team for reading only",
            ));
        }
        self.writable(scope)
    }

    pub fn writable(&self, scope: Scope) -> Result<(), AccountError> {
        if !self.writes {
            return Err(AccountError::forbidden("this api key only reads"));
        }
        match self.access(scope) {
            Some(LabelAccess::Write) => Ok(()),
            Some(LabelAccess::Read) if scope.is_global() => Err(AccountError::forbidden(
                "only registry curators change the global registry",
            )),
            Some(LabelAccess::Read) if scope.is_canvas() => Err(AccountError::forbidden(
                "this canvas is open to you for viewing only",
            )),
            Some(LabelAccess::Read) if scope.is_case() => Err(AccountError::forbidden(
                "this case is closed or open to you for viewing only",
            )),
            Some(LabelAccess::Read) => Err(AccountError::forbidden(
                "team viewers cannot change the registry",
            )),
            None => Err(AccountError::NotFound("scope")),
        }
    }

    pub fn scope(&self, input: &ScopeInput) -> Result<Scope, AccountError> {
        match input {
            ScopeInput::Global => Ok(Scope::Global),
            ScopeInput::User => Ok(Scope::Owned(Owner::User(self.user))),
            ScopeInput::Team { team_id } if self.teams.contains_key(team_id) => {
                Ok(Scope::Owned(Owner::Team(*team_id)))
            }
            ScopeInput::Team { .. } => Err(AccountError::NotFound("team")),
            ScopeInput::Canvas { canvas_id }
                if self.canvas.is_some_and(|(open, _)| open == *canvas_id) =>
            {
                Ok(Scope::Canvas(*canvas_id))
            }
            ScopeInput::Canvas { .. } => Err(AccountError::NotFound("canvas")),
            ScopeInput::Case { case_id } if self.case.is_some_and(|(open, _)| open == *case_id) => {
                Ok(Scope::Case(*case_id))
            }
            ScopeInput::Case { .. } => Err(AccountError::NotFound("case of the open canvas")),
        }
    }

    pub fn redacts(&self, scope: Scope, sensitive: bool) -> bool {
        sensitive && self.access(scope) != Some(LabelAccess::Write)
    }
}

#[cfg(test)]
pub(crate) fn viewer_for_tests(
    user: UserId,
    teams: &[(TeamId, TeamRole)],
    curator: bool,
) -> Viewer {
    Viewer {
        user,
        teams: teams.iter().copied().collect(),
        canvas: None,
        case: None,
        curator,
        writes: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curator_writes_the_global_registry_and_others_read_it() {
        let curator = viewer_for_tests(UserId::new(), &[], true);
        let analyst = viewer_for_tests(UserId::new(), &[], false);

        assert!(curator.writable(Scope::Global).is_ok());
        assert!(matches!(
            analyst.writable(Scope::Global),
            Err(AccountError::Forbidden(_))
        ));
        assert_eq!(analyst.access(Scope::Global), Some(LabelAccess::Read));
    }

    #[test]
    fn a_stranger_team_is_not_even_seen() {
        let me = viewer_for_tests(UserId::new(), &[], false);
        let other = Scope::Owned(Owner::Team(TeamId::new()));

        assert!(matches!(me.writable(other), Err(AccountError::NotFound(_))));
        assert!(
            me.scope(&ScopeInput::Team {
                team_id: TeamId::new()
            })
            .is_err()
        );
    }

    #[test]
    fn sensitive_facts_open_only_to_writers() {
        let team = TeamId::new();
        let viewer = viewer_for_tests(UserId::new(), &[(team, TeamRole::Viewer)], false);
        let editor = viewer_for_tests(UserId::new(), &[(team, TeamRole::Editor)], false);
        let scope = Scope::Owned(Owner::Team(team));

        assert!(viewer.redacts(scope, true));
        assert!(!editor.redacts(scope, true));
        assert!(!viewer.redacts(scope, false));
        assert!(viewer.redacts(Scope::Global, true));
    }

    #[test]
    fn a_canvas_scope_opens_only_on_that_canvas() {
        let canvas = CanvasId::new();
        let mut viewer = viewer_for_tests(UserId::new(), &[], false);

        assert!(matches!(
            viewer.scope(&ScopeInput::Canvas { canvas_id: canvas }),
            Err(AccountError::NotFound(_))
        ));

        viewer.canvas = Some((canvas, CanvasAccess::View));
        let scope = viewer.scope(&ScopeInput::Canvas { canvas_id: canvas }).ok();
        assert_eq!(scope, Some(Scope::Canvas(canvas)));
        assert!(matches!(
            viewer.writable(Scope::Canvas(canvas)),
            Err(AccountError::Forbidden(_))
        ));
        assert_eq!(viewer.access(Scope::Canvas(CanvasId::new())), None);

        viewer.canvas = Some((canvas, CanvasAccess::Edit));
        assert!(viewer.writable(Scope::Canvas(canvas)).is_ok());
        assert_eq!(viewer.visibility().canvas, Some(canvas));
    }

    #[test]
    fn a_case_scope_opens_only_through_that_case() {
        let case = CaseId::new();
        let mut viewer = viewer_for_tests(UserId::new(), &[], false);
        viewer.canvas = Some((CanvasId::new(), CanvasAccess::Edit));

        assert!(viewer.scope(&ScopeInput::Case { case_id: case }).is_err());
        assert!(viewer.writable(Scope::Case(case)).is_err());

        viewer.case = Some((case, CanvasAccess::Edit));
        assert_eq!(
            viewer.scope(&ScopeInput::Case { case_id: case }).ok(),
            Some(Scope::Case(case))
        );
        assert!(viewer.writable(Scope::Case(case)).is_ok());
        assert!(viewer.writable(Scope::Case(CaseId::new())).is_err());
        assert_eq!(viewer.visibility().case, Some(case));
    }
}

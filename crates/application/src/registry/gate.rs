use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use domain::{
    account::{LabelAccess, Owner, TeamId, TeamRole, UserId},
    registry::{Scope, registry_access},
};

use crate::{
    account::{AccountError, User, ports::TeamStore},
    registry::model::{Actor, ScopeInput, Visibility},
};

pub struct Gate {
    teams: Arc<dyn TeamStore>,
    curators: HashSet<String>,
}

impl Gate {
    pub fn new(teams: Arc<dyn TeamStore>, curators: impl IntoIterator<Item = String>) -> Self {
        Self {
            teams,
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
        Ok(Viewer {
            user: actor.user.id,
            teams,
            curator: self.is_curator(&actor.user),
            writes: actor.can_write(),
        })
    }
}

#[derive(Clone, Debug)]
pub struct Viewer {
    pub user: UserId,
    teams: HashMap<TeamId, TeamRole>,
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
        }
    }

    pub fn curator(&self) -> bool {
        self.curator
    }

    pub fn access(&self, scope: Scope) -> Option<LabelAccess> {
        let role = match scope {
            Scope::Owned(Owner::Team(team)) => self.teams.get(&team).copied(),
            _ => None,
        };
        let access = registry_access(self.user, scope, role, self.curator)?;
        Some(if self.writes {
            access
        } else {
            LabelAccess::Read
        })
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
}

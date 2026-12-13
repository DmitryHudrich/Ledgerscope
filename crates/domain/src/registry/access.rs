use crate::{
    account::{LabelAccess, Owner, TeamRole, UserId, label_access},
    registry::Risk,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    Global,
    Owned(Owner),
}

impl Scope {
    pub fn is_global(self) -> bool {
        matches!(self, Self::Global)
    }

    pub fn can_reference(self, other: Scope) -> bool {
        other == Scope::Global || other == self
    }
}

pub fn registry_access(
    viewer: UserId,
    scope: Scope,
    team_role: Option<TeamRole>,
    curator: bool,
) -> Option<LabelAccess> {
    match scope {
        Scope::Global if curator => Some(LabelAccess::Write),
        Scope::Global => Some(LabelAccess::Read),
        Scope::Owned(owner) => label_access(viewer, owner, team_role),
    }
}

pub fn entity_risk(override_risk: Option<Risk>, categories: &[Risk]) -> Option<Risk> {
    override_risk.or_else(|| categories.iter().copied().max())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::TeamId;

    #[test]
    fn the_global_registry_is_read_by_all_and_written_by_curators() {
        let me = UserId::new();

        assert_eq!(
            registry_access(me, Scope::Global, None, false),
            Some(LabelAccess::Read)
        );
        assert_eq!(
            registry_access(me, Scope::Global, None, true),
            Some(LabelAccess::Write)
        );
    }

    #[test]
    fn a_team_overlay_follows_the_team_role() {
        let me = UserId::new();
        let team = Scope::Owned(Owner::Team(TeamId::new()));

        assert_eq!(
            registry_access(me, team, Some(TeamRole::Viewer), true),
            Some(LabelAccess::Read)
        );
        assert_eq!(
            registry_access(me, team, Some(TeamRole::Editor), false),
            Some(LabelAccess::Write)
        );
        assert_eq!(registry_access(me, team, None, true), None);
    }

    #[test]
    fn a_scope_may_lean_on_the_global_registry_but_not_on_another_team() {
        let mine = Scope::Owned(Owner::Team(TeamId::new()));
        let theirs = Scope::Owned(Owner::Team(TeamId::new()));

        assert!(mine.can_reference(Scope::Global));
        assert!(mine.can_reference(mine));
        assert!(!mine.can_reference(theirs));
        assert!(!Scope::Global.can_reference(mine));
    }

    #[test]
    fn the_riskiest_category_wins_unless_overridden() {
        assert_eq!(
            entity_risk(None, &[Risk::Low, Risk::Severe]),
            Some(Risk::Severe)
        );
        assert_eq!(
            entity_risk(Some(Risk::Low), &[Risk::Severe]),
            Some(Risk::Low)
        );
        assert_eq!(entity_risk(None, &[]), None);
    }
}

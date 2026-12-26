use crate::{
    account::{CanvasAccess, CanvasId, CaseId, LabelAccess, Owner, TeamRole, UserId, label_access},
    registry::Risk,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    Global,
    Owned(Owner),
    Canvas(CanvasId),
    Case(CaseId),
}

impl Scope {
    pub fn is_global(self) -> bool {
        matches!(self, Self::Global)
    }

    pub fn is_canvas(self) -> bool {
        matches!(self, Self::Canvas(_))
    }

    pub fn is_case(self) -> bool {
        matches!(self, Self::Case(_))
    }

    pub fn can_reference(self, other: Scope) -> bool {
        other == Scope::Global || other == self
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Owned(Owner::User(_)) => "user",
            Self::Owned(Owner::Team(_)) => "team",
            Self::Canvas(_) => "canvas",
            Self::Case(_) => "case",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ScopeRights {
    pub team_role: Option<TeamRole>,
    pub canvas: Option<CanvasAccess>,
    pub case: Option<CanvasAccess>,
    pub curator: bool,
}

fn layer(access: CanvasAccess) -> LabelAccess {
    if access.can_edit() {
        LabelAccess::Write
    } else {
        LabelAccess::Read
    }
}

pub fn registry_access(viewer: UserId, scope: Scope, rights: ScopeRights) -> Option<LabelAccess> {
    match scope {
        Scope::Global if rights.curator => Some(LabelAccess::Write),
        Scope::Global => Some(LabelAccess::Read),
        Scope::Owned(owner) => label_access(viewer, owner, rights.team_role),
        Scope::Canvas(_) => rights.canvas.map(layer),
        Scope::Case(_) => rights.case.map(layer),
    }
}

pub fn entity_risk(override_risk: Option<Risk>, categories: &[Risk]) -> Option<Risk> {
    override_risk.or_else(|| categories.iter().copied().max())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::TeamId;

    fn rights(
        team_role: Option<TeamRole>,
        canvas: Option<CanvasAccess>,
        curator: bool,
    ) -> ScopeRights {
        ScopeRights {
            team_role,
            canvas,
            case: None,
            curator,
        }
    }

    #[test]
    fn the_global_registry_is_read_by_all_and_written_by_curators() {
        let me = UserId::new();

        assert_eq!(
            registry_access(me, Scope::Global, rights(None, None, false)),
            Some(LabelAccess::Read)
        );
        assert_eq!(
            registry_access(me, Scope::Global, rights(None, None, true)),
            Some(LabelAccess::Write)
        );
    }

    #[test]
    fn a_team_overlay_follows_the_team_role() {
        let me = UserId::new();
        let team = Scope::Owned(Owner::Team(TeamId::new()));

        assert_eq!(
            registry_access(me, team, rights(Some(TeamRole::Viewer), None, true)),
            Some(LabelAccess::Read)
        );
        assert_eq!(
            registry_access(me, team, rights(Some(TeamRole::Editor), None, false)),
            Some(LabelAccess::Write)
        );
        assert_eq!(registry_access(me, team, rights(None, None, true)), None);
    }

    #[test]
    fn a_canvas_layer_follows_the_canvas_access() {
        let me = UserId::new();
        let canvas = Scope::Canvas(CanvasId::new());

        assert_eq!(
            registry_access(me, canvas, rights(None, Some(CanvasAccess::View), true)),
            Some(LabelAccess::Read)
        );
        assert_eq!(
            registry_access(me, canvas, rights(None, Some(CanvasAccess::Edit), false)),
            Some(LabelAccess::Write)
        );
        assert_eq!(registry_access(me, canvas, rights(None, None, true)), None);
    }

    #[test]
    fn a_case_layer_follows_the_case_access_and_not_the_canvas_one() {
        let me = UserId::new();
        let case = Scope::Case(CaseId::new());
        let open = |access| ScopeRights {
            case: Some(access),
            ..ScopeRights::default()
        };

        assert_eq!(
            registry_access(me, case, open(CanvasAccess::View)),
            Some(LabelAccess::Read)
        );
        assert_eq!(
            registry_access(me, case, open(CanvasAccess::Edit)),
            Some(LabelAccess::Write)
        );
        assert_eq!(
            registry_access(me, case, rights(None, Some(CanvasAccess::Manage), true)),
            None
        );
    }

    #[test]
    fn a_canvas_layer_leans_on_the_global_registry_only() {
        let canvas = Scope::Canvas(CanvasId::new());
        let mine = Scope::Owned(Owner::User(UserId::new()));

        assert!(canvas.can_reference(Scope::Global));
        assert!(canvas.can_reference(canvas));
        assert!(!canvas.can_reference(mine));
        assert!(!mine.can_reference(canvas));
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

use std::{io, sync::Arc};

use time::OffsetDateTime;

use domain::{
    account::{Owner, TeamId, UserId},
    registry::{RuleSetId, Scope},
};

use crate::{
    account::{AccountError, StoreError},
    eth::rules::{Rule, RuleSet},
    registry::{Actor, Gate, ScopeInput, Visibility},
};

#[derive(Clone, Debug)]
pub struct StoredRuleSet {
    pub id: RuleSetId,
    pub owner: Owner,
    pub set: RuleSet,
    pub created_by: UserId,
    pub created_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub struct NewRuleSet {
    pub team: Option<TeamId>,
    pub name: String,
    pub rules: Vec<Rule>,
}

#[async_trait::async_trait]
pub trait RuleSetStore: Send + Sync {
    async fn latest(&self, visible: &Visibility) -> Result<Vec<StoredRuleSet>, io::Error>;

    async fn rule_set(
        &self,
        visible: &Visibility,
        id: RuleSetId,
    ) -> Result<Option<StoredRuleSet>, io::Error>;

    async fn version(&self, owner: Owner, name: &str) -> Result<u32, io::Error>;

    async fn insert(&self, set: &StoredRuleSet) -> Result<(), StoreError>;
}

pub struct RuleSetService {
    store: Arc<dyn RuleSetStore>,
    gate: Arc<Gate>,
}

impl RuleSetService {
    pub fn new(store: Arc<dyn RuleSetStore>, gate: Arc<Gate>) -> Self {
        Self { store, gate }
    }

    pub async fn list(&self, actor: &Actor) -> Result<Vec<StoredRuleSet>, AccountError> {
        let visible = self.gate.viewer(actor).await?.visibility();
        Ok(self.store.latest(&visible).await?)
    }

    pub async fn get(&self, actor: &Actor, id: RuleSetId) -> Result<StoredRuleSet, AccountError> {
        let visible = self.gate.viewer(actor).await?.visibility();
        self.store
            .rule_set(&visible, id)
            .await?
            .ok_or(AccountError::NotFound("rule set"))
    }

    pub async fn save(
        &self,
        actor: &Actor,
        new: NewRuleSet,
    ) -> Result<StoredRuleSet, AccountError> {
        let input = match new.team {
            Some(team_id) => ScopeInput::Team { team_id },
            None => ScopeInput::User,
        };
        let (viewer, scope) = self.gate.scoped(actor, &input).await?;
        viewer.writable(scope)?;
        let Scope::Owned(owner) = scope else {
            return Err(AccountError::invalid("a rule set belongs to you or a team"));
        };
        let name = new.name.trim().to_owned();
        if name == RuleSet::standard().name {
            return Err(AccountError::invalid(
                "the standard set never changes, save yours under another name",
            ));
        }
        let version = self
            .store
            .version(owner, &name)
            .await?
            .checked_add(1)
            .ok_or_else(|| AccountError::invalid("too many versions"))?;
        let set = RuleSet {
            name,
            version,
            rules: new.rules,
        };
        set.check().map_err(AccountError::Invalid)?;
        let stored = StoredRuleSet {
            id: RuleSetId::new(),
            owner,
            set,
            created_by: actor.user.id,
            created_at: OffsetDateTime::now_utc(),
        };
        self.store.insert(&stored).await?;
        Ok(stored)
    }
}

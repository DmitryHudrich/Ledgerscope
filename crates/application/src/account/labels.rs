use std::{collections::HashMap, sync::Arc};

use time::OffsetDateTime;

use domain::{
    account::{LabelAccess, LabelId, LabelNote, LabelValue, Owner, TeamId},
    eth::{AddressLabel, EthAddress},
    registry::Scope,
};

use crate::{
    account::{
        AccountError,
        model::{User, UserLabel},
        ports::LabelStore,
    },
    registry::{Actor, Gate, ScopeInput},
};

pub const PERSONAL_SOURCE: &str = "you";
pub const TEAM_SOURCE_PREFIX: &str = "team:";
pub const GLOBAL_SOURCE: &str = "global";
pub const CANVAS_SOURCE: &str = "canvas";
pub const MAX_LABEL_BATCH: usize = 5_000;

#[derive(Clone, Debug)]
pub struct NewLabel {
    pub scope: ScopeInput,
    pub chain_id: u64,
    pub address: EthAddress,
    pub value: String,
    pub note: String,
    pub share_with: Vec<TeamId>,
}

#[derive(Clone, Debug)]
pub struct NewLabels {
    pub scope: ScopeInput,
    pub chain_id: u64,
    pub addresses: Vec<EthAddress>,
    pub value: String,
    pub note: String,
    pub share_with: Vec<TeamId>,
}

#[derive(Clone, Debug)]
pub struct LabelChange {
    pub value: String,
    pub note: String,
    pub share_with: Option<Vec<TeamId>>,
}

#[derive(Clone, Debug)]
pub struct VisibleLabel {
    pub label: UserLabel,
    pub access: LabelAccess,
    pub via: Option<String>,
}

impl VisibleLabel {
    pub fn source(&self) -> String {
        match &self.via {
            Some(team) => format!("{TEAM_SOURCE_PREFIX}{team}"),
            None => label_source(&self.label),
        }
    }
}

#[derive(Debug)]
pub struct LabelBatchItem {
    pub address: EthAddress,
    pub outcome: Result<VisibleLabel, AccountError>,
}

pub struct LabelService {
    labels: Arc<dyn LabelStore>,
    gate: Arc<Gate>,
}

fn order(scope: Scope) -> u8 {
    match scope {
        Scope::Canvas(_) => 0,
        Scope::Owned(Owner::User(_)) => 1,
        Scope::Owned(Owner::Team(_)) => 2,
        Scope::Global => 3,
    }
}

pub fn label_source(label: &UserLabel) -> String {
    match label.scope {
        Scope::Global => GLOBAL_SOURCE.to_owned(),
        Scope::Canvas(_) => CANVAS_SOURCE.to_owned(),
        Scope::Owned(Owner::User(_)) => PERSONAL_SOURCE.to_owned(),
        Scope::Owned(Owner::Team(_)) => format!(
            "{TEAM_SOURCE_PREFIX}{}",
            label.team_name.as_deref().unwrap_or("team")
        ),
    }
}

impl LabelService {
    pub fn new(labels: Arc<dyn LabelStore>, gate: Arc<Gate>) -> Self {
        Self { labels, gate }
    }

    pub async fn visible(
        &self,
        actor: &Actor,
        chain_id: Option<u64>,
        addresses: Option<&[EthAddress]>,
    ) -> Result<Vec<VisibleLabel>, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        Ok(self
            .labels
            .visible(&viewer.visibility(), chain_id, addresses)
            .await?
            .into_iter()
            .filter_map(|label| {
                if let Some(access) = viewer.access(label.scope) {
                    return Some(VisibleLabel {
                        label,
                        access,
                        via: None,
                    });
                }
                let via = label
                    .shared_with
                    .iter()
                    .find(|team| viewer.member_of(team.id))?
                    .name
                    .clone();
                Some(VisibleLabel {
                    label,
                    access: LabelAccess::Read,
                    via: Some(via),
                })
            })
            .collect())
    }

    pub async fn for_graph(
        &self,
        user: &User,
        chain_id: u64,
        addresses: &[EthAddress],
    ) -> Result<HashMap<EthAddress, Vec<AddressLabel>>, AccountError> {
        let mut found: HashMap<EthAddress, Vec<AddressLabel>> = HashMap::new();
        let mut visible = self
            .visible(
                &Actor::session(user.clone()),
                Some(chain_id),
                Some(addresses),
            )
            .await?;
        visible.sort_by_key(|visible| (order(visible.label.scope), visible.label.created_at));

        for item in visible {
            let source = item.source();
            found
                .entry(item.label.address)
                .or_default()
                .push(AddressLabel::new(item.label.value.into_inner(), source));
        }
        Ok(found)
    }

    pub async fn create(&self, actor: &Actor, new: NewLabel) -> Result<VisibleLabel, AccountError> {
        let mut created = self
            .create_many(
                actor,
                NewLabels {
                    scope: new.scope,
                    chain_id: new.chain_id,
                    addresses: vec![new.address],
                    value: new.value,
                    note: new.note,
                    share_with: new.share_with,
                },
            )
            .await?;
        match created.pop() {
            Some(item) => item.outcome,
            None => Err(AccountError::invalid("no address to label")),
        }
    }

    pub async fn create_many(
        &self,
        actor: &Actor,
        new: NewLabels,
    ) -> Result<Vec<LabelBatchItem>, AccountError> {
        if new.addresses.len() > MAX_LABEL_BATCH {
            return Err(AccountError::invalid(format!(
                "at most {MAX_LABEL_BATCH} addresses at a time"
            )));
        }
        let (viewer, scope) = self.gate.scoped(actor, &new.scope).await?;
        viewer.writable(scope)?;
        let value = LabelValue::parse(&new.value)?;
        let note = LabelNote::parse(&new.note)?.into_inner();
        let team_name = match scope {
            Scope::Owned(Owner::Team(team)) => self.labels.team_name(team).await?,
            _ => None,
        };
        let shared_with = self.gate.shares(scope, &new.share_with).await?;

        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for address in new.addresses {
            if !seen.insert(address) {
                continue;
            }
            let now = OffsetDateTime::now_utc();
            let label = UserLabel {
                id: LabelId::new(),
                scope,
                team_name: team_name.clone(),
                shared_with: shared_with.clone(),
                chain_id: new.chain_id,
                address,
                value: value.clone(),
                note: note.clone(),
                created_by: actor.user.id,
                created_at: now,
                updated_at: now,
            };
            let outcome = match self.labels.insert(&label).await {
                Ok(()) => Ok(VisibleLabel {
                    label,
                    access: LabelAccess::Write,
                    via: None,
                }),
                Err(error) => Err(error.into()),
            };
            out.push(LabelBatchItem { address, outcome });
        }
        Ok(out)
    }

    pub async fn update(
        &self,
        actor: &Actor,
        id: LabelId,
        change: LabelChange,
    ) -> Result<VisibleLabel, AccountError> {
        let mut label = self.writable(actor, id).await?;
        label.value = LabelValue::parse(&change.value)?;
        label.note = LabelNote::parse(&change.note)?.into_inner();
        if let Some(teams) = change.share_with {
            label.shared_with = self.gate.shares(label.scope, &teams).await?;
        }
        label.updated_at = OffsetDateTime::now_utc();
        self.labels.update(&label).await?;

        Ok(VisibleLabel {
            label,
            access: LabelAccess::Write,
            via: None,
        })
    }

    pub async fn delete(&self, actor: &Actor, id: LabelId) -> Result<(), AccountError> {
        self.writable(actor, id).await?;
        Ok(self.labels.delete(id).await?)
    }

    async fn writable(&self, actor: &Actor, id: LabelId) -> Result<UserLabel, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let label = self
            .labels
            .label(id, &viewer.visibility())
            .await?
            .ok_or(AccountError::NotFound("label"))?;
        let shared: Vec<TeamId> = label.shared_with.iter().map(|team| team.id).collect();
        viewer.writable_shared(label.scope, &shared)?;
        Ok(label)
    }
}

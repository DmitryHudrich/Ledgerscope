use std::{collections::HashMap, sync::Arc};

use time::OffsetDateTime;

use domain::{
    account::{
        LabelAccess, LabelId, LabelNote, LabelValue, LabelVersionId, Owner, TeamId, UserId,
        bounded_text,
    },
    eth::{AddressLabel, EthAddress, SourceKind},
    registry::{Scope, SourceName},
};

use crate::{
    account::{
        AccountError,
        model::{LabelSource, LabelVersion, User, UserLabel},
        ports::{LabelStore, VersionDeleted},
    },
    registry::{Actor, Gate, ScopeInput, gate::Viewer},
};

pub const PERSONAL_SOURCE: &str = "you";
pub const TEAM_SOURCE_PREFIX: &str = "team:";
pub const GLOBAL_SOURCE: &str = "global";
pub const CANVAS_SOURCE: &str = "canvas";
pub const CASE_SOURCE: &str = "case";
pub const MAX_LABEL_BATCH: usize = 5_000;
pub const MAX_SOURCE_REFERENCE: usize = 500;
pub const FULL_CONFIDENCE: u8 = 100;
pub const MAX_EVIDENCE: usize = 1_000;

pub fn auto_evidence(kind: SourceKind, name: &str, note: &str, reference: &str) -> String {
    let subject = match kind {
        SourceKind::User => return String::new(),
        SourceKind::Provider => "Reported by the service",
        SourceKind::Agent => "Set by the agent",
        SourceKind::Heuristic => "Derived by the heuristic",
    };
    let mut text = format!("{subject} {name}");
    for (title, part) in [("note", note.trim()), ("reference", reference.trim())] {
        if !part.is_empty() {
            text.push_str(&format!("; {title}: {part}"));
        }
    }
    text.chars().take(MAX_EVIDENCE).collect()
}

impl LabelSource {
    fn automatic(&self, note: &str) -> String {
        auto_evidence(self.kind, &self.name, note, &self.reference)
    }
}

#[derive(Clone, Debug, Default)]
pub struct SourceInput {
    pub kind: Option<SourceKind>,
    pub name: Option<String>,
    pub reference: Option<String>,
    pub confidence: Option<u8>,
    pub evidence: Option<String>,
}

impl SourceInput {
    fn resolve(
        &self,
        actor: &Actor,
        current: Option<&LabelSource>,
    ) -> Result<LabelSource, AccountError> {
        let kind = self
            .kind
            .or(current.map(|source| source.kind))
            .unwrap_or_else(|| actor.source_kind());
        let named = self
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty());
        let name = match named {
            Some(name) => SourceName::parse(name)?.into_inner(),
            None => match current {
                Some(current) if current.kind == kind => current.name.clone(),
                _ if kind == actor.source_kind() => {
                    SourceName::parse(&actor.default_source_name())?.into_inner()
                }
                _ => {
                    return Err(AccountError::invalid(
                        "name the source: the provider, the person or the heuristic the label came from",
                    ));
                }
            },
        };
        let reference = match self.reference.as_deref() {
            Some(raw) => bounded_text("source reference", raw, 0, MAX_SOURCE_REFERENCE)?,
            None => current
                .map(|source| source.reference.clone())
                .unwrap_or_default(),
        };
        let confidence = self
            .confidence
            .or(current.map(|source| source.confidence))
            .unwrap_or(FULL_CONFIDENCE);
        if confidence > FULL_CONFIDENCE {
            return Err(AccountError::invalid(
                "confidence is a percent from 0 to 100",
            ));
        }
        let evidence = match self.evidence.as_deref() {
            Some(raw) => bounded_text("evidence", raw, 0, MAX_EVIDENCE)?,
            None => current
                .map(|source| source.evidence.clone())
                .unwrap_or_default(),
        };
        Ok(LabelSource {
            kind,
            name,
            reference,
            confidence,
            evidence,
        })
    }
}

#[derive(Clone, Debug)]
pub struct NewLabel {
    pub scope: ScopeInput,
    pub chain_id: u64,
    pub address: EthAddress,
    pub value: String,
    pub note: String,
    pub source: Option<SourceInput>,
    pub share_with: Vec<TeamId>,
}

#[derive(Clone, Debug)]
pub struct NewLabels {
    pub scope: ScopeInput,
    pub chain_id: u64,
    pub addresses: Vec<EthAddress>,
    pub value: String,
    pub note: String,
    pub source: Option<SourceInput>,
    pub share_with: Vec<TeamId>,
}

#[derive(Clone, Debug)]
pub struct LabelChange {
    pub value: String,
    pub note: String,
    pub source: Option<SourceInput>,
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
    pub(super) labels: Arc<dyn LabelStore>,
    pub(super) gate: Arc<Gate>,
}

fn order(scope: Scope) -> u8 {
    match scope {
        Scope::Canvas(_) => 0,
        Scope::Case(_) => 1,
        Scope::Owned(Owner::User(_)) => 2,
        Scope::Owned(Owner::Team(_)) => 3,
        Scope::Global => 4,
    }
}

pub fn label_source(label: &UserLabel) -> String {
    match label.scope {
        Scope::Global => GLOBAL_SOURCE.to_owned(),
        Scope::Canvas(_) => CANVAS_SOURCE.to_owned(),
        Scope::Case(_) => CASE_SOURCE.to_owned(),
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

    pub async fn authors(&self, ids: &[UserId]) -> Result<Vec<(UserId, String)>, AccountError> {
        Ok(self.labels.user_names(ids).await?)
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
                    source: new.source,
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
        let mut source = new.source.unwrap_or_default().resolve(actor, None)?;
        if source.evidence.is_empty() {
            source.evidence = source.automatic(&note);
        }
        let team_name = match scope {
            Scope::Owned(Owner::Team(team)) => self.labels.team_name(team).await?,
            _ => None,
        };
        let shared_with = self.gate.shares(scope, &new.share_with).await?;

        let mut seen = std::collections::HashSet::new();
        let labels: Vec<UserLabel> = new
            .addresses
            .into_iter()
            .filter(|address| seen.insert(*address))
            .map(|address| {
                let now = OffsetDateTime::now_utc();
                UserLabel {
                    id: LabelId::new(),
                    scope,
                    team_name: team_name.clone(),
                    shared_with: shared_with.clone(),
                    chain_id: new.chain_id,
                    address,
                    value: value.clone(),
                    note: note.clone(),
                    source: source.clone(),
                    created_by: actor.user.id,
                    created_at: now,
                    updated_at: now,
                }
            })
            .collect();
        let kept = self
            .labels
            .insert_new(&labels)
            .await
            .map_err(AccountError::from);
        Ok(labels
            .into_iter()
            .map(|label| LabelBatchItem {
                address: label.address,
                outcome: match &kept {
                    Ok(kept) if kept.contains(&label.id) => Ok(VisibleLabel {
                        label,
                        access: LabelAccess::Write,
                        via: None,
                    }),
                    Ok(_) => Err(AccountError::Conflict(
                        "this address already carries that label".to_owned(),
                    )),
                    Err(error) => Err(error.repeat()),
                },
            })
            .collect())
    }

    pub async fn update(
        &self,
        actor: &Actor,
        id: LabelId,
        change: LabelChange,
    ) -> Result<VisibleLabel, AccountError> {
        let mut label = self.writable(actor, id).await?;
        let value = LabelValue::parse(&change.value)?;
        let note = LabelNote::parse(&change.note)?.into_inner();
        let mut source = match &change.source {
            Some(input) => input.resolve(actor, Some(&label.source))?,
            None => label.source.clone(),
        };
        let previous = label.source.automatic(&label.note);
        if source.evidence.is_empty() || source.evidence == previous {
            source.evidence = source.automatic(&note);
        }
        let revised = value != label.value || note != label.note || source != label.source;
        label.value = value;
        label.note = note;
        label.source = source;
        if let Some(teams) = change.share_with {
            label.shared_with = self.gate.shares(label.scope, &teams).await?;
        }
        label.updated_at = OffsetDateTime::now_utc();
        self.labels
            .update(&label, revised.then_some(actor.user.id))
            .await?;

        Ok(VisibleLabel {
            label,
            access: LabelAccess::Write,
            via: None,
        })
    }

    pub async fn delete(&self, actor: &Actor, id: LabelId) -> Result<(), AccountError> {
        self.writable(actor, id).await?;
        Ok(self.labels.delete(&[id]).await?)
    }

    pub async fn versions(
        &self,
        actor: &Actor,
        id: LabelId,
    ) -> Result<Vec<LabelVersion>, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        self.labels
            .label(id, &viewer.visibility())
            .await?
            .ok_or(AccountError::NotFound("label"))?;
        Ok(self.labels.versions(id).await?)
    }

    pub async fn delete_version(
        &self,
        actor: &Actor,
        id: LabelId,
        version: LabelVersionId,
    ) -> Result<Option<VisibleLabel>, AccountError> {
        self.writable(actor, id).await?;
        match self.labels.delete_version(id, version).await? {
            VersionDeleted::Missing => Err(AccountError::NotFound("label version")),
            VersionDeleted::LabelGone => Ok(None),
            VersionDeleted::Kept => {
                let label = self.writable(actor, id).await?;
                Ok(Some(VisibleLabel {
                    label,
                    access: LabelAccess::Write,
                    via: None,
                }))
            }
        }
    }

    pub(super) async fn writable(
        &self,
        actor: &Actor,
        id: LabelId,
    ) -> Result<UserLabel, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let label = self
            .labels
            .label(id, &viewer.visibility())
            .await?
            .ok_or(AccountError::NotFound("label"))?;
        editable(&viewer, &label)?;
        Ok(label)
    }
}

pub(super) fn editable(viewer: &Viewer, label: &UserLabel) -> Result<(), AccountError> {
    let shared: Vec<TeamId> = label.shared_with.iter().map(|team| team.id).collect();
    viewer.writable_shared(label.scope, &shared)
}

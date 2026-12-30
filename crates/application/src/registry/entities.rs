use std::{collections::HashSet, sync::Arc};

use time::OffsetDateTime;

use domain::{
    account::{LabelAccess, TeamId},
    registry::{
        Alias, Description, EntityId, EntityKind, EntityName, FieldKind, Risk, normalize_fact,
    },
};

use crate::{
    account::AccountError,
    registry::{
        gate::{Gate, Viewer},
        model::{
            Actor, Attribution, CategoryRef, Cluster, Entity, EntityDetail, Fact, Page, Paged,
            ScopeInput,
        },
        ports::{AttributionStore, CategoryStore, EntityFilter, EntityStore, IdentityStore},
    },
};

const MAX_ALIASES: usize = 50;
const MAX_CATEGORIES: usize = 10;

#[derive(Clone, Debug)]
pub struct NewEntity {
    pub scope: ScopeInput,
    pub kind: EntityKind,
    pub name: String,
    pub aliases: Vec<String>,
    pub parent: Option<EntityId>,
    pub categories: Vec<String>,
    pub jurisdiction: Option<String>,
    pub website: Option<String>,
    pub description: String,
    pub risk_override: Option<Risk>,
    pub share_with: Vec<TeamId>,
}

#[derive(Clone, Debug, Default)]
pub struct EntityPatch {
    pub kind: Option<EntityKind>,
    pub name: Option<String>,
    pub aliases: Option<Vec<String>>,
    pub parent: Option<Option<EntityId>>,
    pub categories: Option<Vec<String>>,
    pub jurisdiction: Option<Option<String>>,
    pub website: Option<Option<String>>,
    pub description: Option<String>,
    pub risk_override: Option<Option<Risk>>,
    pub share_with: Option<Vec<TeamId>>,
}

pub struct EntityService {
    entities: Arc<dyn EntityStore>,
    categories: Arc<dyn CategoryStore>,
    identity: Arc<dyn IdentityStore>,
    attributions: Arc<dyn AttributionStore>,
    gate: Arc<Gate>,
}

impl EntityService {
    pub fn new(
        entities: Arc<dyn EntityStore>,
        categories: Arc<dyn CategoryStore>,
        identity: Arc<dyn IdentityStore>,
        attributions: Arc<dyn AttributionStore>,
        gate: Arc<Gate>,
    ) -> Self {
        Self {
            entities,
            categories,
            identity,
            attributions,
            gate,
        }
    }

    pub async fn list(
        &self,
        actor: &Actor,
        filter: EntityFilter,
        page: Page,
    ) -> Result<Paged<Entity>, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let found = self
            .entities
            .entities(&viewer.visibility(), &filter, &page)
            .await?;
        Ok(Paged::cut(found, &page, |entity| entity.id.uuid()))
    }

    pub async fn get(&self, actor: &Actor, id: EntityId) -> Result<EntityDetail, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let visible = viewer.visibility();
        let entity = self.visible(&viewer, id).await?;
        let children = self.entities.children(id, &visible).await?;
        let facts = self
            .identity
            .facts_of(&[id], &visible)
            .await?
            .into_iter()
            .map(|fact| redact(&viewer, fact))
            .collect();
        let relations = self.identity.relations_of(&[id], &visible).await?;
        let shared: Vec<TeamId> = entity.shared_with.iter().map(|team| team.id).collect();
        let access = viewer
            .access_shared(entity.scope, &shared)
            .unwrap_or(LabelAccess::Read);
        Ok(EntityDetail {
            entity,
            children,
            facts,
            relations,
            access,
        })
    }

    pub async fn clusters(
        &self,
        actor: &Actor,
        id: EntityId,
        chain_id: Option<u64>,
    ) -> Result<Vec<Cluster>, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        self.visible(&viewer, id).await?;
        Ok(self
            .entities
            .entity_clusters(id, &viewer.visibility(), chain_id)
            .await?)
    }

    pub async fn attributions(
        &self,
        actor: &Actor,
        id: EntityId,
        page: Page,
    ) -> Result<Paged<Attribution>, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        self.visible(&viewer, id).await?;
        let found = self
            .attributions
            .attributions_of(id, &viewer.visibility(), &page)
            .await?;
        Ok(Paged::cut(found, &page, |attribution| {
            attribution.id.uuid()
        }))
    }

    pub async fn create(&self, actor: &Actor, new: NewEntity) -> Result<Entity, AccountError> {
        let (viewer, scope) = self.gate.scoped(actor, &new.scope).await?;
        viewer.writable(scope)?;

        let parent = match new.parent {
            Some(parent) => {
                let parent = self.visible(&viewer, parent).await?;
                if !scope.can_reference(parent.scope) {
                    return Err(AccountError::invalid(
                        "the parent entity lives in another scope",
                    ));
                }
                Some(parent.as_ref())
            }
            None => None,
        };

        let now = OffsetDateTime::now_utc();
        let shared_with = self.gate.shares(scope, &new.share_with).await?;
        let entity = Entity {
            id: EntityId::new(),
            scope,
            shared_with,
            kind: new.kind,
            name: EntityName::parse(&new.name)?.into_inner(),
            aliases: aliases(new.aliases)?,
            parent,
            categories: self.categories(&new.categories).await?,
            jurisdiction: optional(FieldKind::Country, new.jurisdiction)?,
            website: optional(FieldKind::Url, new.website)?,
            description: Description::parse(&new.description)?.into_inner(),
            risk_override: new.risk_override,
            created_by: actor.user.id,
            created_at: now,
            updated_at: now,
        };
        self.entities.insert_entity(&entity).await?;
        Ok(entity)
    }

    pub async fn update(
        &self,
        actor: &Actor,
        id: EntityId,
        patch: EntityPatch,
    ) -> Result<Entity, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let mut entity = self.visible(&viewer, id).await?;
        let shared: Vec<TeamId> = entity.shared_with.iter().map(|team| team.id).collect();
        viewer.writable_shared(entity.scope, &shared)?;

        if let Some(kind) = patch.kind {
            entity.kind = kind;
        }
        if let Some(name) = patch.name {
            entity.name = EntityName::parse(&name)?.into_inner();
        }
        if let Some(raw) = patch.aliases {
            entity.aliases = aliases(raw)?;
        }
        if let Some(parent) = patch.parent {
            entity.parent = match parent {
                Some(parent) => {
                    if parent == id || self.entities.ancestors(parent).await?.contains(&id) {
                        return Err(AccountError::invalid(
                            "an entity cannot sit under itself or its own children",
                        ));
                    }
                    let parent = self.visible(&viewer, parent).await?;
                    if !entity.scope.can_reference(parent.scope) {
                        return Err(AccountError::invalid(
                            "the parent entity lives in another scope",
                        ));
                    }
                    Some(parent.as_ref())
                }
                None => None,
            };
        }
        if let Some(slugs) = patch.categories {
            entity.categories = self.categories(&slugs).await?;
        }
        if let Some(jurisdiction) = patch.jurisdiction {
            entity.jurisdiction = optional(FieldKind::Country, jurisdiction)?;
        }
        if let Some(website) = patch.website {
            entity.website = optional(FieldKind::Url, website)?;
        }
        if let Some(description) = patch.description {
            entity.description = Description::parse(&description)?.into_inner();
        }
        if let Some(risk) = patch.risk_override {
            entity.risk_override = risk;
        }
        if let Some(teams) = patch.share_with {
            entity.shared_with = self.gate.shares(entity.scope, &teams).await?;
        }
        entity.updated_at = OffsetDateTime::now_utc();
        self.entities.update_entity(&entity).await?;
        Ok(entity)
    }

    async fn visible(&self, viewer: &Viewer, id: EntityId) -> Result<Entity, AccountError> {
        self.entities
            .entity(id, &viewer.visibility())
            .await?
            .ok_or(AccountError::NotFound("entity"))
    }

    async fn categories(&self, slugs: &[String]) -> Result<Vec<CategoryRef>, AccountError> {
        if slugs.len() > MAX_CATEGORIES {
            return Err(AccountError::invalid(format!(
                "an entity takes at most {MAX_CATEGORIES} categories"
            )));
        }
        let wanted: HashSet<&str> = slugs.iter().map(|slug| slug.trim()).collect();
        let known = self.categories.categories().await?;
        let found: Vec<CategoryRef> = known
            .into_iter()
            .filter(|category| wanted.contains(category.slug.as_str()))
            .map(|category| CategoryRef {
                id: category.id,
                slug: category.slug.as_str().to_owned(),
                name: category.name.into_inner(),
                default_risk: category.default_risk,
            })
            .collect();
        if found.len() != wanted.len() {
            let missing: Vec<&str> = wanted
                .into_iter()
                .filter(|slug| !found.iter().any(|category| category.slug == *slug))
                .collect();
            return Err(AccountError::invalid(format!(
                "unknown categories: {}",
                missing.join(", ")
            )));
        }
        Ok(found)
    }
}

pub(crate) fn redact(viewer: &Viewer, fact: Fact) -> Fact {
    if viewer.redacts(fact.scope, fact.sensitive) {
        Fact {
            value: None,
            ..fact
        }
    } else {
        fact
    }
}

fn aliases(raw: Vec<String>) -> Result<Vec<String>, AccountError> {
    if raw.len() > MAX_ALIASES {
        return Err(AccountError::invalid(format!(
            "an entity takes at most {MAX_ALIASES} aliases"
        )));
    }
    let mut seen = HashSet::new();
    let mut aliases = Vec::new();
    for alias in raw {
        let alias = Alias::parse(&alias)?.into_inner();
        if seen.insert(alias.to_lowercase()) {
            aliases.push(alias);
        }
    }
    Ok(aliases)
}

fn optional(kind: FieldKind, raw: Option<String>) -> Result<Option<String>, AccountError> {
    match raw.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(value) => Ok(Some(normalize_fact(kind, &[], value)?)),
    }
}

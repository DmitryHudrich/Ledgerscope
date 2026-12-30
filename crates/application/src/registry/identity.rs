use std::{collections::HashSet, sync::Arc};

use time::OffsetDateTime;

use domain::{
    account::bounded_text,
    registry::{
        EntityId, EntityKind, FactId, FieldId, FieldKey, FieldKind, FieldLabel, RelationId, Scope,
        normalize_fact,
    },
};

use crate::{
    account::AccountError,
    registry::{
        entities::redact,
        gate::{Gate, Viewer},
        model::{
            Actor, Entity, Fact, Field, NewFact, NewRelation, Relation, ScopeInput, UnknownField,
        },
        origin::{Origin, check_period},
        ports::{EntityStore, IdentityStore},
    },
};

const MAX_OPTIONS: usize = 100;
const MAX_UNKNOWN_VALUE: usize = 1_000;
const MAX_RELATION_FACTS: usize = 50;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Adopted {
    pub adopted: u64,
    pub left: u64,
}

#[derive(Clone, Debug)]
pub struct NewField {
    pub scope: ScopeInput,
    pub key: String,
    pub label: String,
    pub kind: FieldKind,
    pub applies_to: Vec<EntityKind>,
    pub multiple: bool,
    pub sensitive: bool,
    pub options: Vec<String>,
    pub position: i32,
}

#[derive(Clone, Debug, Default)]
pub struct FieldPatch {
    pub key: Option<String>,
    pub kind: Option<FieldKind>,
    pub label: Option<String>,
    pub applies_to: Option<Vec<EntityKind>>,
    pub multiple: Option<bool>,
    pub sensitive: Option<bool>,
    pub options: Option<Vec<String>>,
    pub position: Option<i32>,
}

pub struct IdentityService {
    identity: Arc<dyn IdentityStore>,
    entities: Arc<dyn EntityStore>,
    gate: Arc<Gate>,
}

impl IdentityService {
    pub fn new(
        identity: Arc<dyn IdentityStore>,
        entities: Arc<dyn EntityStore>,
        gate: Arc<Gate>,
    ) -> Self {
        Self {
            identity,
            entities,
            gate,
        }
    }

    pub async fn fields(&self, actor: &Actor) -> Result<Vec<Field>, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        Ok(self.identity.fields(&viewer.visibility()).await?)
    }

    pub async fn create_field(&self, actor: &Actor, new: NewField) -> Result<Field, AccountError> {
        let (viewer, scope) = self.gate.scoped(actor, &new.scope).await?;
        viewer.writable(scope)?;
        if scope.is_canvas() || scope.is_case() {
            return Err(AccountError::invalid(
                "fields live in your own, a team or the global scope, not on a canvas or in a case",
            ));
        }
        let key = FieldKey::parse(&new.key)?;
        if !scope.is_global()
            && self
                .identity
                .fields(&viewer.visibility())
                .await?
                .iter()
                .any(|field| field.scope.is_global() && field.key == key)
        {
            return Err(AccountError::Conflict(format!(
                "{key} is already a global field"
            )));
        }

        let now = OffsetDateTime::now_utc();
        let field = Field {
            id: FieldId::new(),
            scope,
            key,
            label: FieldLabel::parse(&new.label)?.into_inner(),
            kind: new.kind,
            applies_to: kinds(new.applies_to),
            multiple: new.multiple,
            sensitive: new.sensitive,
            options: options(new.kind, new.options)?,
            position: new.position,
            created_at: now,
            updated_at: now,
        };
        self.identity.insert_field(&field).await?;
        Ok(field)
    }

    pub async fn update_field(
        &self,
        actor: &Actor,
        id: FieldId,
        patch: FieldPatch,
    ) -> Result<Field, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let mut field = self.field(&viewer, id).await?;
        viewer.writable(field.scope)?;

        if patch
            .key
            .is_some_and(|key| key.trim() != field.key.as_str())
        {
            return Err(AccountError::Unprocessable(
                "a field key never changes, create another field instead".to_owned(),
            ));
        }
        if patch.kind.is_some_and(|kind| kind != field.kind) {
            return Err(AccountError::Unprocessable(
                "a field kind never changes, its facts were checked against it".to_owned(),
            ));
        }
        if let Some(label) = patch.label {
            field.label = FieldLabel::parse(&label)?.into_inner();
        }
        if let Some(applies_to) = patch.applies_to {
            field.applies_to = kinds(applies_to);
        }
        if let Some(multiple) = patch.multiple {
            field.multiple = multiple;
        }
        if let Some(sensitive) = patch.sensitive {
            field.sensitive = sensitive;
        }
        if let Some(raw) = patch.options {
            field.options = options(field.kind, raw)?;
        }
        if let Some(position) = patch.position {
            field.position = position;
        }
        field.updated_at = OffsetDateTime::now_utc();
        self.identity.update_field(&field).await?;
        Ok(field)
    }

    pub async fn retire_field(&self, actor: &Actor, id: FieldId) -> Result<(), AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let field = self.field(&viewer, id).await?;
        viewer.writable(field.scope)?;
        Ok(self
            .identity
            .retire_field(id, OffsetDateTime::now_utc())
            .await?)
    }

    pub async fn add_fact(
        &self,
        actor: &Actor,
        scope: &ScopeInput,
        new: NewFact,
    ) -> Result<Fact, AccountError> {
        self.add_fact_as(actor, &Origin::of(actor), scope, new)
            .await
    }

    pub(crate) async fn add_fact_as(
        &self,
        actor: &Actor,
        origin: &Origin,
        scope: &ScopeInput,
        new: NewFact,
    ) -> Result<Fact, AccountError> {
        let (viewer, scope) = self.gate.scoped(actor, scope).await?;
        let visible = viewer.visibility();
        viewer.writable(scope)?;
        let entity = self.referenced(&viewer, scope, new.entity_id).await?;
        let key = FieldKey::parse(&new.field)?;

        let fields = self.identity.fields(&visible).await?;
        let field = fields
            .iter()
            .filter(|field| field.key == key && scope.can_reference(field.scope))
            .min_by_key(|field| field.scope.is_global());
        if let Some(field) = field
            && !field.applies(entity.kind)
        {
            return Err(AccountError::invalid(format!(
                "{} does not apply to a {}",
                field.key, entity.kind
            )));
        }
        let value = match field {
            Some(field) => normalize_fact(field.kind, &field.options, &new.value)?,
            None => bounded_text("value", &new.value, 1, MAX_UNKNOWN_VALUE)?,
        };

        let existing = self.identity.facts_of(&[entity.id], &visible).await?;
        let same_field = existing
            .iter()
            .filter(|fact| fact.field_key == key.as_str() && fact.scope == scope);
        if same_field
            .clone()
            .any(|fact| fact.value.as_deref() == Some(value.as_str()))
        {
            return Err(AccountError::Conflict(
                "the entity already holds this fact".to_owned(),
            ));
        }
        if field.is_some_and(|field| !field.multiple) && same_field.count() > 0 {
            return Err(AccountError::Conflict(format!(
                "{key} takes one value, retire the old one first"
            )));
        }

        let fact = Fact {
            id: FactId::new(),
            scope,
            entity: entity.id,
            field: field.map(|field| field.id),
            field_key: key.as_str().to_owned(),
            known: field.is_some(),
            sensitive: field.is_none_or(|field| field.sensitive),
            value: Some(value),
            provenance: origin.provenance(&new.provenance)?,
            observed_at: new.observed_at,
            created_by: actor.user.id,
            created_at: OffsetDateTime::now_utc(),
        };
        self.identity.insert_fact(&fact).await?;
        Ok(redact(&viewer, fact))
    }

    pub async fn unknown_fields(&self, actor: &Actor) -> Result<Vec<UnknownField>, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let mut found = self.identity.unknown_fields(&viewer.visibility()).await?;
        for unknown in &mut found {
            if viewer.redacts(unknown.scope, true) {
                unknown.samples.clear();
            }
        }
        Ok(found)
    }

    pub async fn adopt_unknown(
        &self,
        actor: &Actor,
        key: &str,
        field_id: FieldId,
    ) -> Result<Adopted, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let key = FieldKey::parse(key)?;
        let field = self.field(&viewer, field_id).await?;
        if field.key != key {
            return Err(AccountError::invalid(format!(
                "{} is not the field for {key}",
                field.key
            )));
        }
        let facts = self
            .identity
            .unknown_facts(&viewer.visibility(), key.as_str())
            .await?;
        let mut left = 0;
        let mut taken = Vec::new();
        for fact in facts {
            let writable = viewer.writable(fact.scope).is_ok();
            let value = fact
                .value
                .as_deref()
                .map(|raw| normalize_fact(field.kind, &field.options, raw));
            match value {
                Some(Ok(value)) if writable && fact.scope.can_reference(field.scope) => {
                    taken.push((fact.id, value));
                }
                _ => left += 1,
            }
        }
        self.identity.adopt_facts(field.id, &taken).await?;
        Ok(Adopted {
            adopted: taken.len() as u64,
            left,
        })
    }

    pub async fn retire_unknown(&self, actor: &Actor, key: &str) -> Result<u64, AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let key = FieldKey::parse(key)?;
        let facts = self
            .identity
            .unknown_facts(&viewer.visibility(), key.as_str())
            .await?;
        let retired: Vec<FactId> = facts
            .iter()
            .filter(|fact| viewer.writable(fact.scope).is_ok())
            .map(|fact| fact.id)
            .collect();
        self.identity
            .retire_facts(&retired, actor.user.id, OffsetDateTime::now_utc())
            .await?;
        Ok(retired.len() as u64)
    }

    pub async fn retire_fact(
        &self,
        actor: &Actor,
        entity: EntityId,
        id: FactId,
    ) -> Result<(), AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let fact = self
            .identity
            .fact(id, &viewer.visibility())
            .await?
            .filter(|fact| fact.entity == entity)
            .ok_or(AccountError::NotFound("fact"))?;
        viewer.writable(fact.scope)?;
        Ok(self
            .identity
            .retire_facts(&[id], actor.user.id, OffsetDateTime::now_utc())
            .await?)
    }

    pub async fn add_relation(
        &self,
        actor: &Actor,
        scope: &ScopeInput,
        new: NewRelation,
    ) -> Result<Relation, AccountError> {
        self.add_relation_as(actor, &Origin::of(actor), scope, new)
            .await
    }

    pub(crate) async fn add_relation_as(
        &self,
        actor: &Actor,
        origin: &Origin,
        scope: &ScopeInput,
        new: NewRelation,
    ) -> Result<Relation, AccountError> {
        let (viewer, scope) = self.gate.scoped(actor, scope).await?;
        viewer.writable(scope)?;
        if new.from_entity == new.to_entity {
            return Err(AccountError::invalid("an entity relates to another entity"));
        }
        check_period(new.valid_from, new.valid_to)?;
        let from = self.referenced(&viewer, scope, new.from_entity).await?;
        let to = self.referenced(&viewer, scope, new.to_entity).await?;
        let facts = self.basis_facts(&viewer, &new).await?;

        let relation = Relation {
            id: RelationId::new(),
            scope,
            from: from.as_ref(),
            to: to.as_ref(),
            kind: new.kind,
            provenance: origin.provenance(&new.provenance)?,
            facts,
            valid_from: new.valid_from,
            valid_to: new.valid_to,
            created_by: actor.user.id,
            created_at: OffsetDateTime::now_utc(),
        };
        self.identity.insert_relation(&relation).await?;
        Ok(relation)
    }

    async fn basis_facts(
        &self,
        viewer: &Viewer,
        new: &NewRelation,
    ) -> Result<Vec<FactId>, AccountError> {
        if new.facts.is_empty() {
            return Ok(Vec::new());
        }
        if new.facts.len() > MAX_RELATION_FACTS {
            return Err(AccountError::invalid(format!(
                "a relation rests on at most {MAX_RELATION_FACTS} facts"
            )));
        }
        let visible = viewer.visibility();
        let known: HashSet<FactId> = self
            .identity
            .facts_of(&[new.from_entity, new.to_entity], &visible)
            .await?
            .into_iter()
            .map(|fact| fact.id)
            .collect();
        let mut out = Vec::new();
        for id in &new.facts {
            if !known.contains(id) {
                return Err(AccountError::invalid(
                    "a basis fact must belong to one of the two related entities",
                ));
            }
            if !out.contains(id) {
                out.push(*id);
            }
        }
        Ok(out)
    }

    pub async fn retire_relation(
        &self,
        actor: &Actor,
        entity: EntityId,
        id: RelationId,
    ) -> Result<(), AccountError> {
        let viewer = self.gate.viewer(actor).await?;
        let relation = self
            .identity
            .relation(id, &viewer.visibility())
            .await?
            .filter(|relation| relation.from.id == entity || relation.to.id == entity)
            .ok_or(AccountError::NotFound("relation"))?;
        viewer.writable(relation.scope)?;
        Ok(self
            .identity
            .retire_relation(id, actor.user.id, OffsetDateTime::now_utc())
            .await?)
    }

    async fn field(&self, viewer: &Viewer, id: FieldId) -> Result<Field, AccountError> {
        self.identity
            .field(id, &viewer.visibility())
            .await?
            .ok_or(AccountError::NotFound("field"))
    }

    async fn referenced(
        &self,
        viewer: &Viewer,
        scope: Scope,
        id: EntityId,
    ) -> Result<Entity, AccountError> {
        let entity = self
            .entities
            .entity(id, &viewer.visibility())
            .await?
            .ok_or(AccountError::NotFound("entity"))?;
        if !scope.can_reference(entity.scope) {
            return Err(AccountError::invalid("the entity lives in another scope"));
        }
        Ok(entity)
    }
}

fn kinds(raw: Vec<EntityKind>) -> Vec<EntityKind> {
    let mut seen = HashSet::new();
    raw.into_iter().filter(|kind| seen.insert(*kind)).collect()
}

fn options(kind: FieldKind, raw: Vec<String>) -> Result<Vec<String>, AccountError> {
    if kind != FieldKind::Choice {
        return if raw.is_empty() {
            Ok(Vec::new())
        } else {
            Err(AccountError::invalid("only an enum field takes options"))
        };
    }
    if raw.is_empty() || raw.len() > MAX_OPTIONS {
        return Err(AccountError::invalid(format!(
            "an enum field takes 1 to {MAX_OPTIONS} options"
        )));
    }
    let mut seen = HashSet::new();
    let mut options = Vec::new();
    for option in raw {
        let option = bounded_text("option", &option, 1, 64)?;
        if seen.insert(option.clone()) {
            options.push(option);
        }
    }
    Ok(options)
}

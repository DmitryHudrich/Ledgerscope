use std::io;

use application::{
    account::StoreError,
    registry::{EntityRef, Fact, Field, IdentityStore, Relation, UnknownField, Visibility},
};
use domain::{
    account::UserId,
    registry::{EntityId, FactId, FieldId, FieldKey, RelationId},
};
use sqlx::{AssertSqlSafe, postgres::PgRow};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    pg::{
        QueryExt, RowExt, corrupt,
        scope::{scope_columns, scope_of, seen, seen_shared, viewer_teams, viewer_user},
    },
    registry::{PgRegistry, provenance_of, uuids},
};

const FIELD_SELECT: &str = "select f.id, f.owner_user_id, f.owner_team_id, f.canvas_id, f.case_id, f.key, f.label, f.kind, \
     f.applies_to, f.multiple, f.sensitive, f.options, f.position, f.created_at, f.updated_at \
     from identity_fields f";

fn field_of(row: &PgRow) -> Result<Field, io::Error> {
    let key: String = row.got("key")?;
    let applies_to: Vec<String> = row.got("applies_to")?;
    Ok(Field {
        id: FieldId::from_uuid(row.got("id")?),
        scope: scope_of(row)?,
        key: FieldKey::parse(&key).map_err(|_| corrupt("field key"))?,
        label: row.got("label")?,
        kind: row.parsed("kind")?,
        applies_to: applies_to
            .iter()
            .map(|kind| kind.parse().map_err(|_| corrupt("entity kind")))
            .collect::<Result<_, _>>()?,
        multiple: row.got("multiple")?,
        sensitive: row.got("sensitive")?,
        options: row.got("options")?,
        position: row.got("position")?,
        created_at: row.got("created_at")?,
        updated_at: row.got("updated_at")?,
    })
}

const FACT_SELECT: &str = "select x.id, x.owner_user_id, x.owner_team_id, x.canvas_id, x.case_id, \
     x.entity_id, x.field_id, x.field_key, \
     (f.id is not null and f.retired_at is null) as known, coalesce(f.sensitive, true) as sensitive, \
     x.value, x.method, x.source_kind, x.source_name, \
     x.confidence, x.evidence, x.observed_at, x.created_by, x.created_at \
     from identity_facts x left join identity_fields f on f.id = x.field_id";

fn fact_of(row: &PgRow) -> Result<Fact, io::Error> {
    Ok(Fact {
        id: FactId::from_uuid(row.got("id")?),
        scope: scope_of(row)?,
        entity: EntityId::from_uuid(row.got("entity_id")?),
        field: row.got::<Option<Uuid>>("field_id")?.map(FieldId::from_uuid),
        field_key: row.got("field_key")?,
        known: row.got("known")?,
        sensitive: row.got("sensitive")?,
        value: Some(row.got("value")?),
        provenance: provenance_of(row)?,
        observed_at: row.got("observed_at")?,
        created_by: UserId::from_uuid(row.got("created_by")?),
        created_at: row.got("created_at")?,
    })
}

fn unknown_of(row: &PgRow) -> Result<UnknownField, io::Error> {
    let count = |column: &str| -> Result<u64, io::Error> {
        let raw: i64 = row.got(column)?;
        u64::try_from(raw).map_err(|_| corrupt(column))
    };
    Ok(UnknownField {
        key: row.got("field_key")?,
        scope: scope_of(row)?,
        facts: count("facts")?,
        entities: count("entities")?,
        retired_field: row.got::<Option<bool>>("retired_field")?.unwrap_or(false),
        samples: row
            .got::<Option<Vec<String>>>("samples")?
            .unwrap_or_default(),
        last_seen: row.got("last_seen")?,
    })
}

const RELATION_SELECT: &str = "select r.id, r.owner_user_id, r.owner_team_id, r.canvas_id, r.case_id, r.from_entity, \
     fe.name as from_name, fe.kind as from_kind, r.to_entity, te.name as to_name, \
     te.kind as to_kind, r.kind, r.method, r.source_kind, r.source_name, r.confidence, \
     r.evidence, r.valid_from, r.valid_to, r.created_by, r.created_at, r.fact_ids \
     from identity_relations r \
     join registry_entities fe on fe.id = r.from_entity \
     join registry_entities te on te.id = r.to_entity";

fn relation_of(row: &PgRow) -> Result<Relation, io::Error> {
    Ok(Relation {
        id: RelationId::from_uuid(row.got("id")?),
        scope: scope_of(row)?,
        from: EntityRef {
            id: EntityId::from_uuid(row.got("from_entity")?),
            name: row.got("from_name")?,
            kind: row.parsed("from_kind")?,
        },
        to: EntityRef {
            id: EntityId::from_uuid(row.got("to_entity")?),
            name: row.got("to_name")?,
            kind: row.parsed("to_kind")?,
        },
        kind: row.parsed("kind")?,
        provenance: provenance_of(row)?,
        facts: row
            .got::<Vec<Uuid>>("fact_ids")?
            .into_iter()
            .map(FactId::from_uuid)
            .collect(),
        valid_from: row.got("valid_from")?,
        valid_to: row.got("valid_to")?,
        created_by: UserId::from_uuid(row.got("created_by")?),
        created_at: row.got("created_at")?,
    })
}

#[async_trait::async_trait]
impl IdentityStore for PgRegistry {
    async fn fields(&self, visible: &Visibility) -> Result<Vec<Field>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{FIELD_SELECT} where f.retired_at is null and {} order by f.position, f.key",
            seen("f", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .fetch_rows(&self.pool, field_of)
        .await
    }

    async fn field(&self, id: FieldId, visible: &Visibility) -> Result<Option<Field>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{FIELD_SELECT} where f.id = $3 and f.retired_at is null and {}",
            seen("f", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(id.uuid())
        .fetch_row(&self.pool, field_of)
        .await
    }

    async fn insert_field(&self, field: &Field) -> Result<(), StoreError> {
        let scope = scope_columns(field.scope);
        let applies_to: Vec<&str> = field.applies_to.iter().map(|kind| kind.as_str()).collect();
        sqlx::query(
            "insert into identity_fields (id, owner_user_id, owner_team_id, canvas_id, key, label, kind, \
             applies_to, multiple, sensitive, options, position, created_at, updated_at, case_id) \
             values ($1, $2, $3, $14, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $15)",
        )
        .bind(field.id.uuid())
        .bind(scope.user)
        .bind(scope.team)
        .bind(field.key.as_str())
        .bind(&field.label)
        .bind(field.kind.as_str())
        .bind(applies_to)
        .bind(field.multiple)
        .bind(field.sensitive)
        .bind(&field.options)
        .bind(field.position)
        .bind(field.created_at)
        .bind(field.updated_at)
        .bind(scope.canvas)
        .bind(scope.case)
        .run_unique(&self.pool, "this scope already has a field with that key")
        .await?;
        Ok(())
    }

    async fn update_field(&self, field: &Field) -> Result<(), StoreError> {
        let applies_to: Vec<&str> = field.applies_to.iter().map(|kind| kind.as_str()).collect();
        sqlx::query(
            "update identity_fields set label = $2, applies_to = $3, multiple = $4, \
             sensitive = $5, options = $6, position = $7, updated_at = $8 where id = $1",
        )
        .bind(field.id.uuid())
        .bind(&field.label)
        .bind(applies_to)
        .bind(field.multiple)
        .bind(field.sensitive)
        .bind(&field.options)
        .bind(field.position)
        .bind(field.updated_at)
        .run(&self.pool)
        .await?;
        Ok(())
    }

    async fn retire_field(&self, id: FieldId, now: OffsetDateTime) -> Result<(), io::Error> {
        sqlx::query(
            "update identity_fields set retired_at = $2 where id = $1 and retired_at is null",
        )
        .bind(id.uuid())
        .bind(now)
        .run(&self.pool)
        .await?;
        Ok(())
    }

    async fn facts_of(
        &self,
        entities: &[EntityId],
        visible: &Visibility,
    ) -> Result<Vec<Fact>, io::Error> {
        if entities.is_empty() {
            return Ok(Vec::new());
        }
        sqlx::query(AssertSqlSafe(format!(
            "{FACT_SELECT} where x.entity_id = any($3) and x.retired_at is null and {} \
             order by coalesce(f.position, 2147483647), x.field_key, x.confidence desc, \
             x.created_at",
            seen_shared("x", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(uuids(entities, EntityId::uuid))
        .fetch_rows(&self.pool, fact_of)
        .await
    }

    async fn fact(&self, id: FactId, visible: &Visibility) -> Result<Option<Fact>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{FACT_SELECT} where x.id = $3 and x.retired_at is null and {}",
            seen_shared("x", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(id.uuid())
        .fetch_row(&self.pool, fact_of)
        .await
    }

    async fn insert_fact(&self, fact: &Fact) -> Result<(), StoreError> {
        let scope = scope_columns(fact.scope);
        let provenance = &fact.provenance;
        sqlx::query(
            "insert into identity_facts (id, owner_user_id, owner_team_id, canvas_id, entity_id, \
             field_id, value, method, source_kind, source_name, confidence, evidence, \
             observed_at, created_by, created_at, field_key, case_id) \
             values ($1, $2, $3, $15, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $16, $17)",
        )
        .bind(fact.id.uuid())
        .bind(scope.user)
        .bind(scope.team)
        .bind(fact.entity.uuid())
        .bind(fact.field.map(|field| field.uuid()))
        .bind(fact.value.as_deref().unwrap_or_default())
        .bind(provenance.method.as_str())
        .bind(provenance.source_kind.as_str())
        .bind(&provenance.source_name)
        .bind(provenance.confidence.value())
        .bind(&provenance.evidence)
        .bind(fact.observed_at)
        .bind(fact.created_by.uuid())
        .bind(fact.created_at)
        .bind(scope.canvas)
        .bind(&fact.field_key)
        .bind(scope.case)
        .run(&self.pool)
        .await?;
        Ok(())
    }

    async fn unknown_fields(&self, visible: &Visibility) -> Result<Vec<UnknownField>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "select x.field_key, x.owner_user_id, x.owner_team_id, x.canvas_id, x.case_id, \
             count(*) as facts, count(distinct x.entity_id) as entities, \
             bool_or(f.id is not null) as retired_field, \
             (array_agg(distinct x.value))[1:5] as samples, max(x.created_at) as last_seen \
             from identity_facts x left join identity_fields f on f.id = x.field_id \
             where x.retired_at is null and (f.id is null or f.retired_at is not null) and {} \
             group by x.field_key, x.owner_user_id, x.owner_team_id, x.canvas_id, x.case_id \
             order by count(*) desc, x.field_key",
            seen_shared("x", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .fetch_rows(&self.pool, unknown_of)
        .await
    }

    async fn unknown_facts(&self, visible: &Visibility, key: &str) -> Result<Vec<Fact>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{FACT_SELECT} where x.field_key = $3 and x.retired_at is null \
             and (f.id is null or f.retired_at is not null) and {} order by x.created_at",
            seen_shared("x", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(key)
        .fetch_rows(&self.pool, fact_of)
        .await
    }

    async fn adopt_facts(
        &self,
        field: FieldId,
        facts: &[(FactId, String)],
    ) -> Result<(), io::Error> {
        if facts.is_empty() {
            return Ok(());
        }
        let values: Vec<&str> = facts.iter().map(|(_, value)| value.as_str()).collect();
        sqlx::query(
            "update identity_facts x set field_id = $1, value = t.value \
             from unnest($2::uuid[], $3::text[]) as t (id, value) \
             where x.id = t.id and x.retired_at is null",
        )
        .bind(field.uuid())
        .bind(uuids(facts, |(id, _)| id.uuid()))
        .bind(values)
        .run(&self.pool)
        .await?;
        Ok(())
    }

    async fn retire_facts(
        &self,
        ids: &[FactId],
        by: UserId,
        now: OffsetDateTime,
    ) -> Result<(), io::Error> {
        if ids.is_empty() {
            return Ok(());
        }
        sqlx::query(
            "update identity_facts set retired_at = $3, retired_by = $2 \
             where id = any($1) and retired_at is null",
        )
        .bind(uuids(ids, FactId::uuid))
        .bind(by.uuid())
        .bind(now)
        .run(&self.pool)
        .await?;
        Ok(())
    }

    async fn relations_of(
        &self,
        entities: &[EntityId],
        visible: &Visibility,
    ) -> Result<Vec<Relation>, io::Error> {
        if entities.is_empty() {
            return Ok(Vec::new());
        }
        sqlx::query(AssertSqlSafe(format!(
            "{RELATION_SELECT} where (r.from_entity = any($3) or r.to_entity = any($3)) \
             and r.retired_at is null and {} order by r.created_at",
            seen_shared("r", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(uuids(entities, EntityId::uuid))
        .fetch_rows(&self.pool, relation_of)
        .await
    }

    async fn relation(
        &self,
        id: RelationId,
        visible: &Visibility,
    ) -> Result<Option<Relation>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{RELATION_SELECT} where r.id = $3 and r.retired_at is null and {}",
            seen_shared("r", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(id.uuid())
        .fetch_row(&self.pool, relation_of)
        .await
    }

    async fn insert_relation(&self, relation: &Relation) -> Result<(), StoreError> {
        let scope = scope_columns(relation.scope);
        let provenance = &relation.provenance;
        sqlx::query(
            "insert into identity_relations (id, owner_user_id, owner_team_id, canvas_id, from_entity, \
             to_entity, kind, method, source_kind, source_name, confidence, evidence, \
             valid_from, valid_to, created_by, created_at, fact_ids, case_id) \
             values ($1, $2, $3, $16, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $17, $18)",
        )
        .bind(relation.id.uuid())
        .bind(scope.user)
        .bind(scope.team)
        .bind(relation.from.id.uuid())
        .bind(relation.to.id.uuid())
        .bind(relation.kind.as_str())
        .bind(provenance.method.as_str())
        .bind(provenance.source_kind.as_str())
        .bind(&provenance.source_name)
        .bind(provenance.confidence.value())
        .bind(&provenance.evidence)
        .bind(relation.valid_from)
        .bind(relation.valid_to)
        .bind(relation.created_by.uuid())
        .bind(relation.created_at)
        .bind(scope.canvas)
        .bind(relation.facts.iter().map(|fact| fact.uuid()).collect::<Vec<_>>())
        .bind(scope.case)
        .run(&self.pool)
        .await?;
        Ok(())
    }

    async fn retire_relation(
        &self,
        id: RelationId,
        by: UserId,
        now: OffsetDateTime,
    ) -> Result<(), io::Error> {
        sqlx::query(
            "update identity_relations set retired_at = $3, retired_by = $2 \
             where id = $1 and retired_at is null",
        )
        .bind(id.uuid())
        .bind(by.uuid())
        .bind(now)
        .run(&self.pool)
        .await?;
        Ok(())
    }
}

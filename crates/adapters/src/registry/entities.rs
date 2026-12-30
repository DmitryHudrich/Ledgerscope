use std::io;

use application::{
    account::StoreError,
    registry::{
        CategoryRef, Cluster, Entity, EntityFilter, EntityRef, EntityStore, Page, Visibility,
    },
};
use domain::{
    account::UserId,
    registry::{CategoryId, CategorySlug, EntityId},
};
use serde_json::Value;
use sqlx::{AssertSqlSafe, Postgres, Transaction, postgres::PgRow};
use uuid::Uuid;

use crate::{
    pg::{
        QueryExt, ResultExt, RowExt, chain_param, corrupt,
        scope::{
            scope_columns, scope_of, seen, seen_shared, share_ids, shared_teams, viewer_teams,
            viewer_user,
        },
    },
    registry::{
        PgRegistry,
        clusters::{CLUSTER_SELECT, cluster_of},
        limit, uuids,
    },
};

fn like_pattern(search: &str) -> String {
    let escaped = search
        .trim()
        .to_lowercase()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

const ENTITY_SELECT: &str = "select e.id, e.owner_user_id, e.owner_team_id, e.canvas_id, e.case_id, e.kind, e.name, e.aliases, \
     e.parent_id, p.name as parent_name, p.kind as parent_kind, e.jurisdiction, e.website, \
     e.description, e.risk_override, e.created_by, e.created_at, e.updated_at, \
     coalesce((select json_agg(json_build_object('id', c.id, 'slug', c.slug, 'name', c.name, \
     'risk', c.default_risk) order by c.slug) from registry_entity_categories ec \
     join registry_categories c on c.id = ec.category_id where ec.entity_id = e.id), '[]'::json) \
     as categories, \
     coalesce((select json_agg(json_build_object('id', t.id, 'name', t.name) order by lower(t.name)) \
     from teams t where t.id = any(e.shared_team_ids)), '[]'::json) as shared_teams \
     from registry_entities e left join registry_entities p on p.id = e.parent_id";

#[derive(serde::Deserialize)]
struct CategoryJson {
    id: Uuid,
    slug: String,
    name: String,
    risk: String,
}

fn entity_of(row: &PgRow) -> Result<Entity, io::Error> {
    let parent = match row.got::<Option<Uuid>>("parent_id")? {
        Some(id) => Some(EntityRef {
            id: EntityId::from_uuid(id),
            name: row.got("parent_name")?,
            kind: row.parsed("parent_kind")?,
        }),
        None => None,
    };
    let categories: Value = row.got("categories")?;
    let categories: Vec<CategoryJson> =
        serde_json::from_value(categories).map_err(|_| corrupt("entity categories"))?;
    Ok(Entity {
        id: EntityId::from_uuid(row.got("id")?),
        scope: scope_of(row)?,
        shared_with: shared_teams(row)?,
        kind: row.parsed("kind")?,
        name: row.got("name")?,
        aliases: row.got("aliases")?,
        parent,
        categories: categories
            .into_iter()
            .map(|category| {
                Ok(CategoryRef {
                    id: CategoryId::from_uuid(category.id),
                    slug: category.slug,
                    name: category.name,
                    default_risk: category.risk.parse().map_err(|_| corrupt("risk"))?,
                })
            })
            .collect::<Result<_, io::Error>>()?,
        jurisdiction: row.got("jurisdiction")?,
        website: row.got("website")?,
        description: row.got("description")?,
        risk_override: row.parsed_opt("risk_override")?,
        created_by: UserId::from_uuid(row.got("created_by")?),
        created_at: row.got("created_at")?,
        updated_at: row.got("updated_at")?,
    })
}

async fn write_categories(
    tx: &mut Transaction<'static, Postgres>,
    entity: &Entity,
) -> Result<(), StoreError> {
    sqlx::query("delete from registry_entity_categories where entity_id = $1")
        .bind(entity.id.uuid())
        .run(&mut **tx)
        .await?;
    sqlx::query(
        "insert into registry_entity_categories (entity_id, category_id) \
         select $1, unnest($2::uuid[])",
    )
    .bind(entity.id.uuid())
    .bind(uuids(&entity.categories, |category| category.id.uuid()))
    .run(&mut **tx)
    .await?;
    Ok(())
}

#[async_trait::async_trait]
impl EntityStore for PgRegistry {
    async fn entities(
        &self,
        visible: &Visibility,
        filter: &EntityFilter,
        page: &Page,
    ) -> Result<Vec<Entity>, io::Error> {
        let search = filter
            .search
            .as_deref()
            .map(str::trim)
            .filter(|search| !search.is_empty())
            .map(like_pattern);
        sqlx::query(AssertSqlSafe(format!(
            "{ENTITY_SELECT} where {} \
             and ($3::text is null or lower(e.name) like $3 escape '\\' \
                  or exists (select 1 from unnest(e.aliases) alias where lower(alias) like $3 escape '\\')) \
             and ($4::text is null or exists (select 1 from registry_entity_categories ec \
                  join registry_categories c on c.id = ec.category_id \
                  left join registry_categories pc on pc.id = c.parent_id \
                  where ec.entity_id = e.id and (c.slug = $4 or pc.slug = $4))) \
             and ($5::text is null or e.kind = $5) \
             and ($6::uuid is null or e.id < $6) \
             order by e.id desc limit $7",
            seen_shared("e", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(search)
        .bind(filter.category.as_ref().map(CategorySlug::as_str))
        .bind(filter.kind.map(|kind| kind.as_str()))
        .bind(page.after)
        .bind(limit(page))
        .fetch_rows(&self.pool, entity_of)
        .await
    }

    async fn entity(
        &self,
        id: EntityId,
        visible: &Visibility,
    ) -> Result<Option<Entity>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{ENTITY_SELECT} where e.id = $3 and {}",
            seen_shared("e", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(id.uuid())
        .fetch_row(&self.pool, entity_of)
        .await
    }

    async fn entities_named(
        &self,
        name: &str,
        visible: &Visibility,
    ) -> Result<Vec<Entity>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{ENTITY_SELECT} where {} and (lower(e.name) = lower($3) \
             or exists (select 1 from unnest(e.aliases) alias where lower(alias) = lower($3))) \
             order by e.id",
            seen_shared("e", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(name)
        .fetch_rows(&self.pool, entity_of)
        .await
    }

    async fn entities_by_id(&self, ids: &[EntityId]) -> Result<Vec<Entity>, io::Error> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        sqlx::query(AssertSqlSafe(format!(
            "{ENTITY_SELECT} where e.id = any($1)"
        )))
        .bind(uuids(ids, EntityId::uuid))
        .fetch_rows(&self.pool, entity_of)
        .await
    }

    async fn children(
        &self,
        id: EntityId,
        visible: &Visibility,
    ) -> Result<Vec<EntityRef>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "select e.id, e.name, e.kind from registry_entities e \
             where e.parent_id = $3 and {} order by lower(e.name)",
            seen_shared("e", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(id.uuid())
        .fetch_rows(&self.pool, |row| {
            Ok(EntityRef {
                id: EntityId::from_uuid(row.got("id")?),
                name: row.got("name")?,
                kind: row.parsed("kind")?,
            })
        })
        .await
    }

    async fn ancestors(&self, id: EntityId) -> Result<Vec<EntityId>, io::Error> {
        sqlx::query(
            "with recursive up (id, parent_id, depth) as ( \
               select id, parent_id, 0 from registry_entities where id = $1 \
               union all \
               select e.id, e.parent_id, up.depth + 1 from registry_entities e \
               join up on e.id = up.parent_id where up.depth < 64) \
             select id from up",
        )
        .bind(id.uuid())
        .fetch_rows(&self.pool, |row| row.got("id").map(EntityId::from_uuid))
        .await
    }

    async fn insert_entity(&self, entity: &Entity) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        let scope = scope_columns(entity.scope);
        sqlx::query(
            "insert into registry_entities (id, owner_user_id, owner_team_id, canvas_id, kind, name, aliases, \
             parent_id, jurisdiction, website, description, risk_override, created_by, \
             created_at, updated_at, shared_team_ids, case_id) values ($1, $2, $3, $15, $4, $5, $6, $7, $8, $9, $10, $11, $12, \
             $13, $14, $16, $17)",
        )
        .bind(entity.id.uuid())
        .bind(scope.user)
        .bind(scope.team)
        .bind(entity.kind.as_str())
        .bind(&entity.name)
        .bind(&entity.aliases)
        .bind(entity.parent.as_ref().map(|parent| parent.id.uuid()))
        .bind(&entity.jurisdiction)
        .bind(&entity.website)
        .bind(&entity.description)
        .bind(entity.risk_override.map(|risk| risk.as_str()))
        .bind(entity.created_by.uuid())
        .bind(entity.created_at)
        .bind(entity.updated_at)
        .bind(scope.canvas)
        .bind(share_ids(&entity.shared_with))
        .bind(scope.case)
        .run(&mut *tx)
        .await?;
        write_categories(&mut tx, entity).await?;
        tx.commit().await.pg()?;
        Ok(())
    }

    async fn update_entity(&self, entity: &Entity) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        sqlx::query(
            "update registry_entities set kind = $2, name = $3, aliases = $4, parent_id = $5, \
             jurisdiction = $6, website = $7, description = $8, risk_override = $9, \
             updated_at = $10, shared_team_ids = $11 where id = $1",
        )
        .bind(entity.id.uuid())
        .bind(entity.kind.as_str())
        .bind(&entity.name)
        .bind(&entity.aliases)
        .bind(entity.parent.as_ref().map(|parent| parent.id.uuid()))
        .bind(&entity.jurisdiction)
        .bind(&entity.website)
        .bind(&entity.description)
        .bind(entity.risk_override.map(|risk| risk.as_str()))
        .bind(entity.updated_at)
        .bind(share_ids(&entity.shared_with))
        .run(&mut *tx)
        .await?;
        write_categories(&mut tx, entity).await?;
        tx.commit().await.pg()?;
        Ok(())
    }

    async fn entity_clusters(
        &self,
        id: EntityId,
        visible: &Visibility,
        chain_id: Option<u64>,
    ) -> Result<Vec<Cluster>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{CLUSTER_SELECT} where c.retired_at is null and {} \
             and ($4::bigint is null or c.chain_id = $4) \
             and c.id in ( \
               select a.cluster_id from registry_attributions a \
               where a.entity_id = $3 and a.retired_at is null and a.cluster_id is not null and {} \
               union \
               select m.cluster_id from registry_attributions a \
               join registry_cluster_members m on m.chain_id = a.chain_id and m.address = a.address \
               and m.retired_at is null \
               where a.entity_id = $3 and a.retired_at is null and a.address is not null and {}) \
             order by c.size desc, c.id limit 1000",
            seen("c", 1, 2),
            seen_shared("a", 1, 2),
            seen_shared("a", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(id.uuid())
        .bind(chain_id.map(chain_param).transpose()?)
        .fetch_rows(&self.pool, cluster_of)
        .await
    }
}

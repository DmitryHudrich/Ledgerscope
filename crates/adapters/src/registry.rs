use std::{io, str::FromStr};

use sqlx::{AssertSqlSafe, PgPool, Postgres, Row, Transaction, postgres::PgRow};
use time::OffsetDateTime;
use uuid::Uuid;

use application::{
    account::{StoreError, User},
    registry::{
        ApiKey, ApiKeyStore, Attribution, AttributionStore, Category, CategoryRef, CategoryStore,
        Claim, ClaimStore, Cluster, ClusterStore, Dismissal, DismissalStore, Entity, EntityFilter,
        EntityRef, EntityStore, Fact, Field, IdentityStore, Member, Operation, Page, Provenance,
        Relation, SharedTeam, Target, UnknownField, Visibility,
    },
};
use domain::{
    account::{CanvasId, CaseId, Owner, TeamId, UserId},
    eth::{EthAddress, SourceKind},
    registry::{
        ApiKeyId, AttributionId, CategoryId, CategoryName, CategorySlug, ClaimId, ClaimStatus,
        ClusterId, Confidence, DismissalId, EntityId, FactId, FieldId, FieldKey, MemberId,
        OperationId, RelationId, Scope,
    },
};

use crate::account::postgres::{
    address_bytes, chain_of, chain_param, corrupt, failed, stored, user_of,
};

#[derive(Clone)]
pub struct PgRegistry {
    pool: PgPool,
}

impl PgRegistry {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    async fn begin(&self) -> Result<Transaction<'static, Postgres>, io::Error> {
        self.pool.begin().await.map_err(failed)
    }
}

pub(crate) fn seen(alias: &str, user: usize, groups: usize) -> String {
    format!(
        "(({alias}.owner_user_id is null and {alias}.owner_team_id is null \
         and {alias}.canvas_id is null and {alias}.case_id is null) \
         or {alias}.owner_user_id = ${user} or {alias}.owner_team_id = any(${groups}) \
         or {alias}.canvas_id = any(${groups}) or {alias}.case_id = any(${groups}))"
    )
}

pub(crate) fn seen_shared(alias: &str, user: usize, groups: usize) -> String {
    format!(
        "({} or {alias}.shared_team_ids && ${groups})",
        seen(alias, user, groups)
    )
}

pub(crate) fn viewer_user(visible: &Visibility) -> Option<Uuid> {
    visible.user.map(|user| user.uuid())
}

pub(crate) fn viewer_teams(visible: &Visibility) -> Vec<Uuid> {
    visible
        .teams
        .iter()
        .map(TeamId::uuid)
        .chain(visible.canvas.map(|canvas| canvas.uuid()))
        .chain(visible.case.map(|case| case.uuid()))
        .collect()
}

#[derive(Clone, Copy, Default)]
pub(crate) struct ScopeColumns {
    pub user: Option<Uuid>,
    pub team: Option<Uuid>,
    pub canvas: Option<Uuid>,
    pub case: Option<Uuid>,
}

pub(crate) fn scope_columns(scope: Scope) -> ScopeColumns {
    let mut columns = ScopeColumns::default();
    match scope {
        Scope::Global => {}
        Scope::Owned(Owner::User(user)) => columns.user = Some(user.uuid()),
        Scope::Owned(Owner::Team(team)) => columns.team = Some(team.uuid()),
        Scope::Canvas(canvas) => columns.canvas = Some(canvas.uuid()),
        Scope::Case(case) => columns.case = Some(case.uuid()),
    }
    columns
}

fn scope_key(scope: Scope) -> Uuid {
    match scope {
        Scope::Global => Uuid::nil(),
        Scope::Owned(Owner::User(user)) => user.uuid(),
        Scope::Owned(Owner::Team(team)) => team.uuid(),
        Scope::Canvas(canvas) => canvas.uuid(),
        Scope::Case(case) => case.uuid(),
    }
}

pub(crate) fn scope_of(row: &PgRow) -> Result<Scope, io::Error> {
    let id = |column: &str| row.try_get::<Option<Uuid>, _>(column).map_err(failed);
    match (
        id("owner_user_id")?,
        id("owner_team_id")?,
        id("canvas_id")?,
        id("case_id")?,
    ) {
        (None, None, None, None) => Ok(Scope::Global),
        (Some(user), None, None, None) => Ok(Scope::Owned(Owner::User(UserId::from_uuid(user)))),
        (None, Some(team), None, None) => Ok(Scope::Owned(Owner::Team(TeamId::from_uuid(team)))),
        (None, None, Some(canvas), None) => Ok(Scope::Canvas(CanvasId::from_uuid(canvas))),
        (None, None, None, Some(case)) => Ok(Scope::Case(CaseId::from_uuid(case))),
        _ => Err(corrupt("registry scope")),
    }
}

fn parsed<T: FromStr>(row: &PgRow, column: &str) -> Result<T, io::Error> {
    let raw: String = row.try_get(column).map_err(failed)?;
    raw.parse().map_err(|_| corrupt(column))
}

fn parsed_opt<T: FromStr>(row: &PgRow, column: &str) -> Result<Option<T>, io::Error> {
    let raw: Option<String> = row.try_get(column).map_err(failed)?;
    raw.map(|raw| raw.parse().map_err(|_| corrupt(column)))
        .transpose()
}

fn source_kind_of(row: &PgRow) -> Result<SourceKind, io::Error> {
    let raw: String = row.try_get("source_kind").map_err(failed)?;
    SourceKind::parse(&raw).ok_or_else(|| corrupt("source kind"))
}

fn confidence_of(row: &PgRow) -> Result<Confidence, io::Error> {
    let raw: f32 = row.try_get("confidence").map_err(failed)?;
    Confidence::parse(raw).map_err(|_| corrupt("confidence"))
}

fn provenance_of(row: &PgRow) -> Result<Provenance, io::Error> {
    Ok(Provenance {
        method: parsed(row, "method")?,
        source_kind: source_kind_of(row)?,
        source_name: row.try_get("source_name").map_err(failed)?,
        confidence: confidence_of(row)?,
        evidence: row.try_get("evidence").map_err(failed)?,
    })
}

fn uuid_of(row: &PgRow, column: &str) -> Result<Uuid, io::Error> {
    row.try_get(column).map_err(failed)
}

fn address_of(row: &PgRow, column: &str) -> Result<EthAddress, io::Error> {
    let raw: Vec<u8> = row.try_get(column).map_err(failed)?;
    EthAddress::try_from(raw).map_err(|_| corrupt("registry address"))
}

fn size_of(row: &PgRow) -> Result<u64, io::Error> {
    let raw: i32 = row.try_get("size").map_err(failed)?;
    u64::try_from(raw).map_err(|_| corrupt("cluster size"))
}

fn limit(page: &Page) -> i64 {
    i64::try_from(page.fetch()).unwrap_or(i64::MAX)
}

fn like_pattern(search: &str) -> String {
    let escaped = search
        .trim()
        .to_lowercase()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

fn items_columns(items: &[(u64, EthAddress)]) -> Result<(Vec<i64>, Vec<Vec<u8>>), io::Error> {
    let chains = items
        .iter()
        .map(|(chain, _)| chain_param(*chain))
        .collect::<Result<Vec<_>, _>>()?;
    let addresses = items
        .iter()
        .map(|(_, address)| address_bytes(address))
        .collect();
    Ok((chains, addresses))
}

fn uuids<T>(ids: &[T], uuid: impl Fn(&T) -> Uuid) -> Vec<Uuid> {
    ids.iter().map(uuid).collect()
}

fn category_of(row: &PgRow) -> Result<Category, io::Error> {
    let slug: String = row.try_get("slug").map_err(failed)?;
    let name: String = row.try_get("name").map_err(failed)?;
    Ok(Category {
        id: CategoryId::from_uuid(uuid_of(row, "id")?),
        slug: CategorySlug::parse(&slug).map_err(|_| corrupt("category slug"))?,
        name: CategoryName::parse(&name).map_err(|_| corrupt("category name"))?,
        parent: row
            .try_get::<Option<Uuid>, _>("parent_id")
            .map_err(failed)?
            .map(CategoryId::from_uuid),
        default_risk: parsed(row, "default_risk")?,
        created_at: row.try_get("created_at").map_err(failed)?,
        updated_at: row.try_get("updated_at").map_err(failed)?,
    })
}

const CATEGORY_SELECT: &str = "select id, slug, name, parent_id, default_risk, created_at, updated_at \
     from registry_categories";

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
struct TeamJson {
    id: Uuid,
    name: String,
}

pub(crate) fn shared_teams(row: &PgRow) -> Result<Vec<SharedTeam>, io::Error> {
    let raw: serde_json::Value = row.try_get("shared_teams").map_err(failed)?;
    let teams: Vec<TeamJson> = serde_json::from_value(raw).map_err(|_| corrupt("shared teams"))?;
    Ok(teams
        .into_iter()
        .map(|team| SharedTeam {
            id: TeamId::from_uuid(team.id),
            name: team.name,
        })
        .collect())
}

pub(crate) fn share_ids(teams: &[SharedTeam]) -> Vec<Uuid> {
    teams.iter().map(|team| team.id.uuid()).collect()
}

#[derive(serde::Deserialize)]
struct CategoryJson {
    id: Uuid,
    slug: String,
    name: String,
    risk: String,
}

fn entity_of(row: &PgRow) -> Result<Entity, io::Error> {
    let parent = match row
        .try_get::<Option<Uuid>, _>("parent_id")
        .map_err(failed)?
    {
        Some(id) => Some(EntityRef {
            id: EntityId::from_uuid(id),
            name: row.try_get("parent_name").map_err(failed)?,
            kind: parsed(row, "parent_kind")?,
        }),
        None => None,
    };
    let categories: serde_json::Value = row.try_get("categories").map_err(failed)?;
    let categories: Vec<CategoryJson> =
        serde_json::from_value(categories).map_err(|_| corrupt("entity categories"))?;
    Ok(Entity {
        id: EntityId::from_uuid(uuid_of(row, "id")?),
        scope: scope_of(row)?,
        shared_with: shared_teams(row)?,
        kind: parsed(row, "kind")?,
        name: row.try_get("name").map_err(failed)?,
        aliases: row.try_get("aliases").map_err(failed)?,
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
        jurisdiction: row.try_get("jurisdiction").map_err(failed)?,
        website: row.try_get("website").map_err(failed)?,
        description: row.try_get("description").map_err(failed)?,
        risk_override: parsed_opt(row, "risk_override")?,
        created_by: UserId::from_uuid(uuid_of(row, "created_by")?),
        created_at: row.try_get("created_at").map_err(failed)?,
        updated_at: row.try_get("updated_at").map_err(failed)?,
    })
}

const CLUSTER_SELECT: &str = "select c.id, c.owner_user_id, c.owner_team_id, c.canvas_id, c.case_id, c.chain_id, c.size, \
     c.created_by, c.created_at, c.updated_at, c.retired_at, c.merged_into from registry_clusters c";

fn cluster_of(row: &PgRow) -> Result<Cluster, io::Error> {
    Ok(Cluster {
        id: ClusterId::from_uuid(uuid_of(row, "id")?),
        scope: scope_of(row)?,
        chain_id: chain_of(row, "chain_id")?,
        size: size_of(row)?,
        created_by: UserId::from_uuid(uuid_of(row, "created_by")?),
        created_at: row.try_get("created_at").map_err(failed)?,
        updated_at: row.try_get("updated_at").map_err(failed)?,
        retired_at: row.try_get("retired_at").map_err(failed)?,
        merged_into: row
            .try_get::<Option<Uuid>, _>("merged_into")
            .map_err(failed)?
            .map(ClusterId::from_uuid),
    })
}

const MEMBER_COLUMNS: &str =
    "m.id, m.cluster_id, m.chain_id, m.address, m.heuristic, m.added_by_op, m.added_at";

fn member_of(row: &PgRow) -> Result<Member, io::Error> {
    Ok(Member {
        id: MemberId::from_uuid(uuid_of(row, "id")?),
        cluster: ClusterId::from_uuid(uuid_of(row, "cluster_id")?),
        chain_id: chain_of(row, "chain_id")?,
        address: address_of(row, "address")?,
        heuristic: parsed(row, "heuristic")?,
        added_by_op: OperationId::from_uuid(uuid_of(row, "added_by_op")?),
        added_at: row.try_get("added_at").map_err(failed)?,
    })
}

const ATTRIBUTION_COLUMNS: &str = "a.id, a.owner_user_id, a.owner_team_id, a.canvas_id, a.case_id, a.target, a.chain_id, \
     a.address, a.cluster_id, a.entity_id, a.role, a.method, a.source_kind, a.source_name, \
     a.confidence, a.evidence, a.valid_from, a.valid_to, a.created_by, a.created_at, \
     a.added_by_op, a.restored_from";

fn attribution_of(row: &PgRow) -> Result<Attribution, io::Error> {
    let target: String = row.try_get("target").map_err(failed)?;
    let target = match target.as_str() {
        "address" => Target::Address(address_of(row, "address")?),
        "cluster" => Target::Cluster(ClusterId::from_uuid(uuid_of(row, "cluster_id")?)),
        _ => return Err(corrupt("attribution target")),
    };
    Ok(Attribution {
        id: AttributionId::from_uuid(uuid_of(row, "id")?),
        scope: scope_of(row)?,
        chain_id: chain_of(row, "chain_id")?,
        target,
        entity: EntityId::from_uuid(uuid_of(row, "entity_id")?),
        role: parsed(row, "role")?,
        provenance: provenance_of(row)?,
        valid_from: row.try_get("valid_from").map_err(failed)?,
        valid_to: row.try_get("valid_to").map_err(failed)?,
        created_by: UserId::from_uuid(uuid_of(row, "created_by")?),
        created_at: row.try_get("created_at").map_err(failed)?,
        added_by_op: OperationId::from_uuid(uuid_of(row, "added_by_op")?),
        restored_from: row
            .try_get::<Option<Uuid>, _>("restored_from")
            .map_err(failed)?
            .map(AttributionId::from_uuid),
    })
}

const OPERATION_SELECT: &str = "select o.id, o.owner_user_id, o.owner_team_id, o.canvas_id, o.case_id, o.kind, o.reason, \
     o.cluster_ids, o.payload, o.actor_id, u.name as actor_name, o.source_kind, o.source_name, \
     o.reverts, o.reverted_by, o.created_at \
     from registry_operations o join users u on u.id = o.actor_id";

fn operation_of(row: &PgRow) -> Result<Operation, io::Error> {
    let clusters: Vec<Uuid> = row.try_get("cluster_ids").map_err(failed)?;
    Ok(Operation {
        id: OperationId::from_uuid(uuid_of(row, "id")?),
        scope: scope_of(row)?,
        kind: parsed(row, "kind")?,
        reason: row.try_get("reason").map_err(failed)?,
        clusters: clusters.into_iter().map(ClusterId::from_uuid).collect(),
        payload: row.try_get("payload").map_err(failed)?,
        actor: UserId::from_uuid(uuid_of(row, "actor_id")?),
        actor_name: row.try_get("actor_name").map_err(failed)?,
        source_kind: source_kind_of(row)?,
        source_name: row.try_get("source_name").map_err(failed)?,
        reverts: row
            .try_get::<Option<Uuid>, _>("reverts")
            .map_err(failed)?
            .map(OperationId::from_uuid),
        reverted_by: row
            .try_get::<Option<Uuid>, _>("reverted_by")
            .map_err(failed)?
            .map(OperationId::from_uuid),
        created_at: row.try_get("created_at").map_err(failed)?,
    })
}

async fn insert_operation(
    tx: &mut Transaction<'static, Postgres>,
    op: &Operation,
) -> Result<(), StoreError> {
    let scope = scope_columns(op.scope);
    sqlx::query(
        "insert into registry_operations (id, owner_user_id, owner_team_id, canvas_id, kind, reason, \
         cluster_ids, payload, actor_id, source_kind, source_name, reverts, created_at, case_id) \
         values ($1, $2, $3, $13, $4, $5, $6, $7, $8, $9, $10, $11, $12, $14)",
    )
    .bind(op.id.uuid())
    .bind(scope.user)
    .bind(scope.team)
    .bind(op.kind.as_str())
    .bind(&op.reason)
    .bind(uuids(&op.clusters, ClusterId::uuid))
    .bind(&op.payload)
    .bind(op.actor.uuid())
    .bind(op.source_kind.as_str())
    .bind(&op.source_name)
    .bind(op.reverts.map(|id| id.uuid()))
    .bind(op.created_at)
    .bind(scope.canvas)
    .bind(scope.case)
    .execute(&mut **tx)
    .await
    .map_err(|error| StoreError::Io(failed(error)))?;
    Ok(())
}

async fn recount(
    tx: &mut Transaction<'static, Postgres>,
    clusters: &[Uuid],
    now: OffsetDateTime,
) -> Result<(), StoreError> {
    sqlx::query(
        "update registry_clusters c set updated_at = $2, size = (select count(*) \
         from registry_cluster_members m where m.cluster_id = c.id and m.retired_at is null) \
         where c.id = any($1)",
    )
    .bind(clusters)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(|error| StoreError::Io(failed(error)))?;
    Ok(())
}

async fn lock_live(
    tx: &mut Transaction<'static, Postgres>,
    clusters: &[Uuid],
) -> Result<(), StoreError> {
    let locked = sqlx::query(
        "select id from registry_clusters where id = any($1) and retired_at is null for update",
    )
    .bind(clusters)
    .fetch_all(&mut **tx)
    .await
    .map_err(|error| StoreError::Io(failed(error)))?;
    if locked.len() != clusters.len() {
        return Err(StoreError::Conflict(
            "a cluster changed meanwhile, reload it".to_owned(),
        ));
    }
    Ok(())
}

async fn insert_members(
    tx: &mut Transaction<'static, Postgres>,
    scope: Scope,
    members: &[Member],
) -> Result<(), StoreError> {
    let ids = uuids(members, |member| member.id.uuid());
    let clusters = uuids(members, |member| member.cluster.uuid());
    let chains = members
        .iter()
        .map(|member| chain_param(member.chain_id))
        .collect::<Result<Vec<_>, _>>()?;
    let addresses: Vec<Vec<u8>> = members.iter().map(|m| address_bytes(&m.address)).collect();
    let heuristics: Vec<&str> = members.iter().map(|m| m.heuristic.as_str()).collect();
    let ops = uuids(members, |member| member.added_by_op.uuid());
    let added: Vec<OffsetDateTime> = members.iter().map(|member| member.added_at).collect();
    sqlx::query(
        "insert into registry_cluster_members (id, cluster_id, scope, chain_id, address, \
         heuristic, added_by_op, added_at) \
         select t.id, t.cluster_id, $3, t.chain_id, t.address, t.heuristic, t.op, t.added_at \
         from unnest($1::uuid[], $2::uuid[], $4::bigint[], $5::bytea[], $6::text[], $7::uuid[], \
         $8::timestamptz[]) as t(id, cluster_id, chain_id, address, heuristic, op, added_at)",
    )
    .bind(ids)
    .bind(clusters)
    .bind(scope_key(scope))
    .bind(chains)
    .bind(addresses)
    .bind(heuristics)
    .bind(ops)
    .bind(added)
    .execute(&mut **tx)
    .await
    .map_err(|error| {
        stored(
            error,
            "some addresses already sit in another cluster of this scope, merge the clusters instead",
        )
    })?;
    Ok(())
}

async fn moved_attributions(
    tx: &mut Transaction<'static, Postgres>,
    op: &Operation,
    filter: &str,
    target_cluster: Option<Uuid>,
    bind: Vec<Uuid>,
) -> Result<(), StoreError> {
    sqlx::query(AssertSqlSafe(format!(
        "with moved as (update registry_attributions set retired_at = $2, retired_by_op = $1 \
         where retired_at is null and {filter} returning *) \
         insert into registry_attributions (id, owner_user_id, owner_team_id, canvas_id, case_id, target, \
         chain_id, address, cluster_id, entity_id, role, method, source_kind, source_name, confidence, \
         evidence, valid_from, valid_to, created_by, created_at, added_by_op, restored_from) \
         select gen_random_uuid(), owner_user_id, owner_team_id, canvas_id, case_id, target, chain_id, \
         address, \
         coalesce($4, cluster_id), entity_id, role, method, source_kind, source_name, confidence, \
         evidence, valid_from, valid_to, created_by, created_at, $1, id from moved"
    )))
    .bind(op.id.uuid())
    .bind(op.created_at)
    .bind(bind)
    .bind(target_cluster)
    .execute(&mut **tx)
    .await
    .map_err(|error| StoreError::Io(failed(error)))?;
    Ok(())
}

#[async_trait::async_trait]
impl CategoryStore for PgRegistry {
    async fn categories(&self) -> Result<Vec<Category>, io::Error> {
        sqlx::query(AssertSqlSafe(format!("{CATEGORY_SELECT} order by slug")))
            .fetch_all(&self.pool)
            .await
            .map_err(failed)?
            .iter()
            .map(category_of)
            .collect()
    }

    async fn category(&self, id: CategoryId) -> Result<Option<Category>, io::Error> {
        sqlx::query(AssertSqlSafe(format!("{CATEGORY_SELECT} where id = $1")))
            .bind(id.uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(failed)?
            .map(|row| category_of(&row))
            .transpose()
    }

    async fn insert_category(&self, category: &Category) -> Result<(), StoreError> {
        sqlx::query(
            "insert into registry_categories (id, slug, name, parent_id, default_risk, \
             created_at, updated_at) values ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(category.id.uuid())
        .bind(category.slug.as_str())
        .bind(category.name.as_str())
        .bind(category.parent.map(|id| id.uuid()))
        .bind(category.default_risk.as_str())
        .bind(category.created_at)
        .bind(category.updated_at)
        .execute(&self.pool)
        .await
        .map_err(|error| stored(error, "a category with this slug exists"))?;
        Ok(())
    }

    async fn update_category(&self, category: &Category) -> Result<(), StoreError> {
        sqlx::query(
            "update registry_categories set name = $2, parent_id = $3, default_risk = $4, \
             updated_at = $5 where id = $1",
        )
        .bind(category.id.uuid())
        .bind(category.name.as_str())
        .bind(category.parent.map(|id| id.uuid()))
        .bind(category.default_risk.as_str())
        .bind(category.updated_at)
        .execute(&self.pool)
        .await
        .map_err(|error| StoreError::Io(failed(error)))?;
        Ok(())
    }

    async fn delete_category(&self, id: CategoryId) -> Result<bool, StoreError> {
        let done = sqlx::query("delete from registry_categories where id = $1")
            .bind(id.uuid())
            .execute(&self.pool)
            .await
            .map_err(|error| match &error {
                sqlx::Error::Database(database) if database.is_foreign_key_violation() => {
                    StoreError::Conflict(
                        "entities or child categories still use this category".to_owned(),
                    )
                }
                _ => StoreError::Io(failed(error)),
            })?;
        Ok(done.rows_affected() > 0)
    }
}

async fn write_categories(
    tx: &mut Transaction<'static, Postgres>,
    entity: &Entity,
) -> Result<(), StoreError> {
    sqlx::query("delete from registry_entity_categories where entity_id = $1")
        .bind(entity.id.uuid())
        .execute(&mut **tx)
        .await
        .map_err(|error| StoreError::Io(failed(error)))?;
    sqlx::query(
        "insert into registry_entity_categories (entity_id, category_id) \
         select $1, unnest($2::uuid[])",
    )
    .bind(entity.id.uuid())
    .bind(uuids(&entity.categories, |category| category.id.uuid()))
    .execute(&mut **tx)
    .await
    .map_err(|error| StoreError::Io(failed(error)))?;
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
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(entity_of)
        .collect()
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
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?
        .map(|row| entity_of(&row))
        .transpose()
    }

    async fn entities_by_id(&self, ids: &[EntityId]) -> Result<Vec<Entity>, io::Error> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        sqlx::query(AssertSqlSafe(format!(
            "{ENTITY_SELECT} where e.id = any($1)"
        )))
        .bind(uuids(ids, EntityId::uuid))
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(entity_of)
        .collect()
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
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(|row| {
            Ok(EntityRef {
                id: EntityId::from_uuid(uuid_of(row, "id")?),
                name: row.try_get("name").map_err(failed)?,
                kind: parsed(row, "kind")?,
            })
        })
        .collect()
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
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(|row| uuid_of(row, "id").map(EntityId::from_uuid))
        .collect()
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
        .execute(&mut *tx)
        .await
        .map_err(|error| StoreError::Io(failed(error)))?;
        write_categories(&mut tx, entity).await?;
        tx.commit().await.map_err(failed)?;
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
        .execute(&mut *tx)
        .await
        .map_err(|error| StoreError::Io(failed(error)))?;
        write_categories(&mut tx, entity).await?;
        tx.commit().await.map_err(failed)?;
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
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(cluster_of)
        .collect()
    }
}

#[async_trait::async_trait]
impl ClusterStore for PgRegistry {
    async fn cluster(
        &self,
        id: ClusterId,
        visible: &Visibility,
    ) -> Result<Option<Cluster>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{CLUSTER_SELECT} where c.id = $3 and {}",
            seen("c", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(id.uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?
        .map(|row| cluster_of(&row))
        .transpose()
    }

    async fn clusters(
        &self,
        ids: &[ClusterId],
        visible: &Visibility,
    ) -> Result<Vec<Cluster>, io::Error> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        sqlx::query(AssertSqlSafe(format!(
            "{CLUSTER_SELECT} where c.id = any($3) and {}",
            seen("c", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(uuids(ids, ClusterId::uuid))
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(cluster_of)
        .collect()
    }

    async fn members(&self, id: ClusterId, page: &Page) -> Result<Vec<Member>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "select {MEMBER_COLUMNS} from registry_cluster_members m \
             where m.cluster_id = $1 and m.retired_at is null and ($2::uuid is null or m.id < $2) \
             order by m.id desc limit $3"
        )))
        .bind(id.uuid())
        .bind(page.after)
        .bind(limit(page))
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(member_of)
        .collect()
    }

    async fn memberships(
        &self,
        visible: &Visibility,
        addresses: &[(u64, EthAddress)],
    ) -> Result<Vec<Member>, io::Error> {
        if addresses.is_empty() {
            return Ok(Vec::new());
        }
        let (chains, bytes) = items_columns(addresses)?;
        sqlx::query(AssertSqlSafe(format!(
            "select {MEMBER_COLUMNS} from registry_cluster_members m \
             join registry_clusters c on c.id = m.cluster_id \
             join unnest($3::bigint[], $4::bytea[]) as q (chain_id, address) \
               on q.chain_id = m.chain_id and q.address = m.address \
             where m.retired_at is null and c.retired_at is null and {}",
            seen("c", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(chains)
        .bind(bytes)
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(member_of)
        .collect()
    }

    async fn create_cluster(
        &self,
        op: &Operation,
        cluster: &Cluster,
        members: &[Member],
    ) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        insert_operation(&mut tx, op).await?;
        let scope = scope_columns(cluster.scope);
        sqlx::query(
            "insert into registry_clusters (id, owner_user_id, owner_team_id, canvas_id, chain_id, size, \
             created_by, created_at, updated_at, added_by_op, case_id) \
             values ($1, $2, $3, $9, $4, 0, $5, $6, $7, $8, $10)",
        )
        .bind(cluster.id.uuid())
        .bind(scope.user)
        .bind(scope.team)
        .bind(chain_param(cluster.chain_id)?)
        .bind(cluster.created_by.uuid())
        .bind(cluster.created_at)
        .bind(cluster.updated_at)
        .bind(op.id.uuid())
        .bind(scope.canvas)
        .bind(scope.case)
        .execute(&mut *tx)
        .await
        .map_err(|error| StoreError::Io(failed(error)))?;
        insert_members(&mut tx, cluster.scope, members).await?;
        recount(&mut tx, &[cluster.id.uuid()], op.created_at).await?;
        tx.commit().await.map_err(failed)?;
        Ok(())
    }

    async fn add_members(
        &self,
        op: &Operation,
        cluster: ClusterId,
        members: &[Member],
    ) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        lock_live(&mut tx, &[cluster.uuid()]).await?;
        insert_operation(&mut tx, op).await?;
        insert_members(&mut tx, op.scope, members).await?;
        recount(&mut tx, &[cluster.uuid()], op.created_at).await?;
        tx.commit().await.map_err(failed)?;
        Ok(())
    }

    async fn merge_clusters(
        &self,
        op: &Operation,
        target: ClusterId,
        sources: &[ClusterId],
    ) -> Result<(), StoreError> {
        let sources = uuids(sources, ClusterId::uuid);
        let all: Vec<Uuid> = sources.iter().copied().chain([target.uuid()]).collect();
        let mut tx = self.begin().await?;
        lock_live(&mut tx, &all).await?;
        insert_operation(&mut tx, op).await?;

        sqlx::query(
            "with moved as (update registry_cluster_members set retired_at = $3, \
             retired_by_op = $2 where cluster_id = any($1) and retired_at is null \
             returning scope, chain_id, address, heuristic) \
             insert into registry_cluster_members (id, cluster_id, scope, chain_id, address, \
             heuristic, added_by_op, added_at) \
             select gen_random_uuid(), $4, scope, chain_id, address, heuristic, $2, $3 from moved",
        )
        .bind(&sources)
        .bind(op.id.uuid())
        .bind(op.created_at)
        .bind(target.uuid())
        .execute(&mut *tx)
        .await
        .map_err(|error| StoreError::Io(failed(error)))?;

        moved_attributions(
            &mut tx,
            op,
            "cluster_id = any($3)",
            Some(target.uuid()),
            sources.clone(),
        )
        .await?;

        sqlx::query(
            "update registry_clusters set retired_at = $3, retired_by_op = $2, \
             merged_into = $4, updated_at = $3 where id = any($1)",
        )
        .bind(&sources)
        .bind(op.id.uuid())
        .bind(op.created_at)
        .bind(target.uuid())
        .execute(&mut *tx)
        .await
        .map_err(|error| StoreError::Io(failed(error)))?;

        recount(&mut tx, &all, op.created_at).await?;
        tx.commit().await.map_err(failed)?;
        Ok(())
    }

    async fn split_cluster(
        &self,
        op: &Operation,
        source: ClusterId,
        split: &Cluster,
        addresses: &[EthAddress],
    ) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        lock_live(&mut tx, &[source.uuid()]).await?;
        insert_operation(&mut tx, op).await?;
        let scope = scope_columns(split.scope);
        sqlx::query(
            "insert into registry_clusters (id, owner_user_id, owner_team_id, canvas_id, chain_id, size, \
             created_by, created_at, updated_at, added_by_op, case_id) \
             values ($1, $2, $3, $9, $4, 0, $5, $6, $7, $8, $10)",
        )
        .bind(split.id.uuid())
        .bind(scope.user)
        .bind(scope.team)
        .bind(chain_param(split.chain_id)?)
        .bind(split.created_by.uuid())
        .bind(split.created_at)
        .bind(split.updated_at)
        .bind(op.id.uuid())
        .bind(scope.canvas)
        .bind(scope.case)
        .execute(&mut *tx)
        .await
        .map_err(|error| StoreError::Io(failed(error)))?;

        let bytes: Vec<Vec<u8>> = addresses.iter().map(address_bytes).collect();
        let moved = sqlx::query(
            "with moved as (update registry_cluster_members set retired_at = $3, \
             retired_by_op = $2 where cluster_id = $1 and retired_at is null \
             and address = any($5) returning scope, chain_id, address, heuristic) \
             insert into registry_cluster_members (id, cluster_id, scope, chain_id, address, \
             heuristic, added_by_op, added_at) \
             select gen_random_uuid(), $4, scope, chain_id, address, heuristic, $2, $3 from moved",
        )
        .bind(source.uuid())
        .bind(op.id.uuid())
        .bind(op.created_at)
        .bind(split.id.uuid())
        .bind(bytes)
        .execute(&mut *tx)
        .await
        .map_err(|error| StoreError::Io(failed(error)))?;
        if moved.rows_affected() != addresses.len() as u64 {
            return Err(StoreError::Conflict(
                "some of these addresses are not in the cluster".to_owned(),
            ));
        }

        recount(&mut tx, &[source.uuid(), split.id.uuid()], op.created_at).await?;
        tx.commit().await.map_err(failed)?;
        Ok(())
    }

    async fn operation(
        &self,
        id: OperationId,
        visible: &Visibility,
    ) -> Result<Option<Operation>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{OPERATION_SELECT} where o.id = $3 and {}",
            seen("o", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(id.uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?
        .map(|row| operation_of(&row))
        .transpose()
    }

    async fn history(
        &self,
        cluster: ClusterId,
        visible: &Visibility,
        page: &Page,
    ) -> Result<Vec<Operation>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{OPERATION_SELECT} where o.cluster_ids @> array[$3]::uuid[] and {} \
             and ($4::uuid is null or o.id < $4) order by o.id desc limit $5",
            seen("o", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(cluster.uuid())
        .bind(page.after)
        .bind(limit(page))
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(operation_of)
        .collect()
    }

    async fn revert(&self, op: OperationId, revert: &Operation) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        let original = op.uuid();
        let row =
            sqlx::query("select reverted_by from registry_operations where id = $1 for update")
                .bind(original)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|error| StoreError::Io(failed(error)))?
                .ok_or_else(|| StoreError::Conflict("the operation is gone".to_owned()))?;
        let reverted_by: Option<Uuid> = row.try_get("reverted_by").map_err(failed)?;
        if reverted_by.is_some() {
            return Err(StoreError::Conflict(
                "this operation is already reverted".to_owned(),
            ));
        }

        let changed: i64 = sqlx::query_scalar(
            "select (select count(*) from registry_cluster_members \
                     where added_by_op = $1 and retired_at is not null) \
                  + (select count(*) from registry_attributions \
                     where added_by_op = $1 and retired_at is not null) \
                  + (select count(*) from registry_clusters \
                     where added_by_op = $1 and retired_at is not null)",
        )
        .bind(original)
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| StoreError::Io(failed(error)))?;
        if changed > 0 {
            return Err(StoreError::Conflict(
                "later operations changed what this one did, revert them first".to_owned(),
            ));
        }

        insert_operation(&mut tx, revert).await?;
        let new = revert.id.uuid();
        let now = revert.created_at;

        let statements = [
            "update registry_clusters set retired_at = null, retired_by_op = null, \
             merged_into = null, updated_at = $3 where retired_by_op = $1",
            "update registry_clusters set retired_at = $3, retired_by_op = $2, updated_at = $3 \
             where added_by_op = $1 and retired_at is null",
            "update registry_cluster_members set retired_at = $3, retired_by_op = $2 \
             where added_by_op = $1 and retired_at is null",
            "update registry_cluster_members set retired_at = null, retired_by_op = null \
             where retired_by_op = $1",
            "update registry_attributions set retired_at = $3, retired_by_op = $2 \
             where added_by_op = $1 and retired_at is null",
            "update registry_attributions set retired_at = null, retired_by_op = null \
             where retired_by_op = $1",
            "update registry_operations set reverted_by = $2 where id = $1",
        ];
        for statement in statements {
            sqlx::query(statement)
                .bind(original)
                .bind(new)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(|error| {
                    stored(
                        error,
                        "an address moved to another cluster since, it cannot come back",
                    )
                })?;
        }

        recount(&mut tx, &uuids(&revert.clusters, ClusterId::uuid), now).await?;
        tx.commit().await.map_err(failed)?;
        Ok(())
    }
}

#[async_trait::async_trait]
impl AttributionStore for PgRegistry {
    async fn attributions_on(
        &self,
        visible: &Visibility,
        addresses: &[(u64, EthAddress)],
        clusters: &[ClusterId],
    ) -> Result<Vec<Attribution>, io::Error> {
        if addresses.is_empty() && clusters.is_empty() {
            return Ok(Vec::new());
        }
        let (chains, bytes) = items_columns(addresses)?;
        sqlx::query(AssertSqlSafe(format!(
            "select {ATTRIBUTION_COLUMNS} from registry_attributions a \
             where a.retired_at is null and {} and ( \
               (a.target = 'address' and (a.chain_id, a.address) in \
                 (select * from unnest($3::bigint[], $4::bytea[]))) \
               or (a.target = 'cluster' and a.cluster_id = any($5)))",
            seen_shared("a", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(chains)
        .bind(bytes)
        .bind(uuids(clusters, ClusterId::uuid))
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(attribution_of)
        .collect()
    }

    async fn attributions_within(
        &self,
        visible: &Visibility,
        clusters: &[ClusterId],
    ) -> Result<Vec<(ClusterId, Attribution)>, io::Error> {
        if clusters.is_empty() {
            return Ok(Vec::new());
        }
        sqlx::query(AssertSqlSafe(format!(
            "select m.cluster_id as within_cluster, {ATTRIBUTION_COLUMNS} \
             from registry_cluster_members m \
             join registry_attributions a on a.chain_id = m.chain_id and a.address = m.address \
             where m.cluster_id = any($3) and m.retired_at is null and a.retired_at is null \
             and a.target = 'address' and {}",
            seen_shared("a", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(uuids(clusters, ClusterId::uuid))
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(|row| {
            Ok((
                ClusterId::from_uuid(uuid_of(row, "within_cluster")?),
                attribution_of(row)?,
            ))
        })
        .collect()
    }

    async fn attributions_of(
        &self,
        entity: EntityId,
        visible: &Visibility,
        page: &Page,
    ) -> Result<Vec<Attribution>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "select {ATTRIBUTION_COLUMNS} from registry_attributions a \
             where a.entity_id = $3 and a.retired_at is null and {} \
             and ($4::uuid is null or a.id < $4) order by a.id desc limit $5",
            seen_shared("a", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(entity.uuid())
        .bind(page.after)
        .bind(limit(page))
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(attribution_of)
        .collect()
    }

    async fn attribution(
        &self,
        id: AttributionId,
        visible: &Visibility,
    ) -> Result<Option<Attribution>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "select {ATTRIBUTION_COLUMNS} from registry_attributions a \
             where a.id = $3 and a.retired_at is null and {}",
            seen_shared("a", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(id.uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?
        .map(|row| attribution_of(&row))
        .transpose()
    }

    async fn insert_attribution(
        &self,
        op: &Operation,
        attribution: &Attribution,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        insert_operation(&mut tx, op).await?;
        let scope = scope_columns(attribution.scope);
        let (target, address, cluster) = match attribution.target {
            Target::Address(address) => ("address", Some(address_bytes(&address)), None),
            Target::Cluster(cluster) => ("cluster", None, Some(cluster.uuid())),
        };
        if let Some(cluster) = cluster {
            lock_live(&mut tx, &[cluster]).await?;
        }
        let provenance = &attribution.provenance;
        sqlx::query(
            "insert into registry_attributions (id, owner_user_id, owner_team_id, canvas_id, target, \
             chain_id, address, cluster_id, entity_id, role, method, source_kind, source_name, \
             confidence, evidence, valid_from, valid_to, created_by, created_at, added_by_op, case_id) \
             values ($1, $2, $3, $20, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, \
             $17, $18, $19, $21)",
        )
        .bind(attribution.id.uuid())
        .bind(scope.user)
        .bind(scope.team)
        .bind(target)
        .bind(chain_param(attribution.chain_id)?)
        .bind(address)
        .bind(cluster)
        .bind(attribution.entity.uuid())
        .bind(attribution.role.as_str())
        .bind(provenance.method.as_str())
        .bind(provenance.source_kind.as_str())
        .bind(&provenance.source_name)
        .bind(provenance.confidence.value())
        .bind(&provenance.evidence)
        .bind(attribution.valid_from)
        .bind(attribution.valid_to)
        .bind(attribution.created_by.uuid())
        .bind(attribution.created_at)
        .bind(op.id.uuid())
        .bind(scope.canvas)
        .bind(scope.case)
        .execute(&mut *tx)
        .await
        .map_err(|error| StoreError::Io(failed(error)))?;
        tx.commit().await.map_err(failed)?;
        Ok(())
    }

    async fn retire_attribution(
        &self,
        op: &Operation,
        id: AttributionId,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        insert_operation(&mut tx, op).await?;
        let done = sqlx::query(
            "update registry_attributions set retired_at = $3, retired_by_op = $2 \
             where id = $1 and retired_at is null",
        )
        .bind(id.uuid())
        .bind(op.id.uuid())
        .bind(op.created_at)
        .execute(&mut *tx)
        .await
        .map_err(|error| StoreError::Io(failed(error)))?;
        if done.rows_affected() == 0 {
            return Err(StoreError::Conflict(
                "the attribution is already retired".to_owned(),
            ));
        }
        tx.commit().await.map_err(failed)?;
        Ok(())
    }
}

const FIELD_SELECT: &str = "select f.id, f.owner_user_id, f.owner_team_id, f.canvas_id, f.case_id, f.key, f.label, f.kind, \
     f.applies_to, f.multiple, f.sensitive, f.options, f.position, f.created_at, f.updated_at \
     from identity_fields f";

fn field_of(row: &PgRow) -> Result<Field, io::Error> {
    let key: String = row.try_get("key").map_err(failed)?;
    let applies_to: Vec<String> = row.try_get("applies_to").map_err(failed)?;
    Ok(Field {
        id: FieldId::from_uuid(uuid_of(row, "id")?),
        scope: scope_of(row)?,
        key: FieldKey::parse(&key).map_err(|_| corrupt("field key"))?,
        label: row.try_get("label").map_err(failed)?,
        kind: parsed(row, "kind")?,
        applies_to: applies_to
            .iter()
            .map(|kind| kind.parse().map_err(|_| corrupt("entity kind")))
            .collect::<Result<_, _>>()?,
        multiple: row.try_get("multiple").map_err(failed)?,
        sensitive: row.try_get("sensitive").map_err(failed)?,
        options: row.try_get("options").map_err(failed)?,
        position: row.try_get("position").map_err(failed)?,
        created_at: row.try_get("created_at").map_err(failed)?,
        updated_at: row.try_get("updated_at").map_err(failed)?,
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
        id: FactId::from_uuid(uuid_of(row, "id")?),
        scope: scope_of(row)?,
        entity: EntityId::from_uuid(uuid_of(row, "entity_id")?),
        field: row
            .try_get::<Option<Uuid>, _>("field_id")
            .map_err(failed)?
            .map(FieldId::from_uuid),
        field_key: row.try_get("field_key").map_err(failed)?,
        known: row.try_get("known").map_err(failed)?,
        sensitive: row.try_get("sensitive").map_err(failed)?,
        value: Some(row.try_get("value").map_err(failed)?),
        provenance: provenance_of(row)?,
        observed_at: row.try_get("observed_at").map_err(failed)?,
        created_by: UserId::from_uuid(uuid_of(row, "created_by")?),
        created_at: row.try_get("created_at").map_err(failed)?,
    })
}

const RELATION_SELECT: &str = "select r.id, r.owner_user_id, r.owner_team_id, r.canvas_id, r.case_id, r.from_entity, \
     fe.name as from_name, fe.kind as from_kind, r.to_entity, te.name as to_name, \
     te.kind as to_kind, r.kind, r.method, r.source_kind, r.source_name, r.confidence, \
     r.evidence, r.valid_from, r.valid_to, r.created_by, r.created_at, r.fact_ids \
     from identity_relations r \
     join registry_entities fe on fe.id = r.from_entity \
     join registry_entities te on te.id = r.to_entity";

fn unknown_of(row: &PgRow) -> Result<UnknownField, io::Error> {
    let count = |column: &str| -> Result<u64, io::Error> {
        let raw: i64 = row.try_get(column).map_err(failed)?;
        u64::try_from(raw).map_err(|_| corrupt(column))
    };
    Ok(UnknownField {
        key: row.try_get("field_key").map_err(failed)?,
        scope: scope_of(row)?,
        facts: count("facts")?,
        entities: count("entities")?,
        retired_field: row
            .try_get::<Option<bool>, _>("retired_field")
            .map_err(failed)?
            .unwrap_or(false),
        samples: row
            .try_get::<Option<Vec<String>>, _>("samples")
            .map_err(failed)?
            .unwrap_or_default(),
        last_seen: row.try_get("last_seen").map_err(failed)?,
    })
}

fn relation_of(row: &PgRow) -> Result<Relation, io::Error> {
    Ok(Relation {
        id: RelationId::from_uuid(uuid_of(row, "id")?),
        scope: scope_of(row)?,
        from: EntityRef {
            id: EntityId::from_uuid(uuid_of(row, "from_entity")?),
            name: row.try_get("from_name").map_err(failed)?,
            kind: parsed(row, "from_kind")?,
        },
        to: EntityRef {
            id: EntityId::from_uuid(uuid_of(row, "to_entity")?),
            name: row.try_get("to_name").map_err(failed)?,
            kind: parsed(row, "to_kind")?,
        },
        kind: parsed(row, "kind")?,
        provenance: provenance_of(row)?,
        facts: row
            .try_get::<Vec<Uuid>, _>("fact_ids")
            .map_err(failed)?
            .into_iter()
            .map(FactId::from_uuid)
            .collect(),
        valid_from: row.try_get("valid_from").map_err(failed)?,
        valid_to: row.try_get("valid_to").map_err(failed)?,
        created_by: UserId::from_uuid(uuid_of(row, "created_by")?),
        created_at: row.try_get("created_at").map_err(failed)?,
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
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(field_of)
        .collect()
    }

    async fn field(&self, id: FieldId, visible: &Visibility) -> Result<Option<Field>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{FIELD_SELECT} where f.id = $3 and f.retired_at is null and {}",
            seen("f", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(id.uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?
        .map(|row| field_of(&row))
        .transpose()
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
        .execute(&self.pool)
        .await
        .map_err(|error| stored(error, "this scope already has a field with that key"))?;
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
        .execute(&self.pool)
        .await
        .map_err(|error| StoreError::Io(failed(error)))?;
        Ok(())
    }

    async fn retire_field(&self, id: FieldId, now: OffsetDateTime) -> Result<(), io::Error> {
        sqlx::query(
            "update identity_fields set retired_at = $2 where id = $1 and retired_at is null",
        )
        .bind(id.uuid())
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(failed)?;
        Ok(())
    }

    async fn facts(&self, entity: EntityId, visible: &Visibility) -> Result<Vec<Fact>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{FACT_SELECT} where x.entity_id = $3 and x.retired_at is null and {} \
             order by coalesce(f.position, 2147483647), x.field_key, x.confidence desc, \
             x.created_at",
            seen_shared("x", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(entity.uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(fact_of)
        .collect()
    }

    async fn fact(&self, id: FactId, visible: &Visibility) -> Result<Option<Fact>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{FACT_SELECT} where x.id = $3 and x.retired_at is null and {}",
            seen_shared("x", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(id.uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?
        .map(|row| fact_of(&row))
        .transpose()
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
        .execute(&self.pool)
        .await
        .map_err(|error| StoreError::Io(failed(error)))?;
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
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(unknown_of)
        .collect()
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
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(fact_of)
        .collect()
    }

    async fn adopt_fact(&self, id: FactId, field: FieldId, value: &str) -> Result<(), io::Error> {
        sqlx::query(
            "update identity_facts set field_id = $2, value = $3 \
             where id = $1 and retired_at is null",
        )
        .bind(id.uuid())
        .bind(field.uuid())
        .bind(value)
        .execute(&self.pool)
        .await
        .map_err(failed)?;
        Ok(())
    }

    async fn retire_fact(
        &self,
        id: FactId,
        by: UserId,
        now: OffsetDateTime,
    ) -> Result<(), io::Error> {
        sqlx::query(
            "update identity_facts set retired_at = $3, retired_by = $2 \
             where id = $1 and retired_at is null",
        )
        .bind(id.uuid())
        .bind(by.uuid())
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(failed)?;
        Ok(())
    }

    async fn relations(
        &self,
        entity: EntityId,
        visible: &Visibility,
    ) -> Result<Vec<Relation>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{RELATION_SELECT} where (r.from_entity = $3 or r.to_entity = $3) \
             and r.retired_at is null and {} order by r.created_at",
            seen_shared("r", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(entity.uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(relation_of)
        .collect()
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
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?
        .map(|row| relation_of(&row))
        .transpose()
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
        .execute(&self.pool)
        .await
        .map_err(|error| StoreError::Io(failed(error)))?;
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
        .execute(&self.pool)
        .await
        .map_err(failed)?;
        Ok(())
    }
}

const CLAIM_SELECT: &str = "select c.id, c.owner_user_id, c.owner_team_id, c.canvas_id, c.case_id, c.payload, \
     c.source_kind, c.source_name, c.confidence, c.status, c.created_by, c.created_at, \
     c.decided_by, c.decided_at, c.decision_note, c.result_id from identity_claims c";

fn claim_of(row: &PgRow) -> Result<Claim, io::Error> {
    let payload: serde_json::Value = row.try_get("payload").map_err(failed)?;
    Ok(Claim {
        id: ClaimId::from_uuid(uuid_of(row, "id")?),
        scope: scope_of(row)?,
        payload: serde_json::from_value(payload).map_err(|_| corrupt("claim payload"))?,
        source_kind: source_kind_of(row)?,
        source_name: row.try_get("source_name").map_err(failed)?,
        confidence: confidence_of(row)?,
        status: parsed(row, "status")?,
        created_by: UserId::from_uuid(uuid_of(row, "created_by")?),
        created_at: row.try_get("created_at").map_err(failed)?,
        decided_by: row
            .try_get::<Option<Uuid>, _>("decided_by")
            .map_err(failed)?
            .map(UserId::from_uuid),
        decided_at: row.try_get("decided_at").map_err(failed)?,
        decision_note: row.try_get("decision_note").map_err(failed)?,
        result_id: row.try_get("result_id").map_err(failed)?,
    })
}

fn claim_kind(claim: &Claim) -> &'static str {
    match claim.payload {
        application::registry::ClaimPayload::Attribution(_) => "attribution",
        application::registry::ClaimPayload::Fact(_) => "fact",
        application::registry::ClaimPayload::Relation(_) => "relation",
    }
}

#[async_trait::async_trait]
impl ClaimStore for PgRegistry {
    async fn claims(
        &self,
        visible: &Visibility,
        status: Option<ClaimStatus>,
        page: &Page,
    ) -> Result<Vec<Claim>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{CLAIM_SELECT} where {} and ($3::text is null or c.status = $3) \
             and ($4::uuid is null or c.id < $4) order by c.id desc limit $5",
            seen("c", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(status.map(|status| status.as_str()))
        .bind(page.after)
        .bind(limit(page))
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(claim_of)
        .collect()
    }

    async fn claim(&self, id: ClaimId, visible: &Visibility) -> Result<Option<Claim>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{CLAIM_SELECT} where c.id = $3 and {}",
            seen("c", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(id.uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?
        .map(|row| claim_of(&row))
        .transpose()
    }

    async fn insert_claim(&self, claim: &Claim) -> Result<(), StoreError> {
        let scope = scope_columns(claim.scope);
        let payload = serde_json::to_value(&claim.payload)
            .map_err(|error| StoreError::Io(io::Error::other(error)))?;
        sqlx::query(
            "insert into identity_claims (id, owner_user_id, owner_team_id, canvas_id, kind, payload, \
             source_kind, source_name, confidence, status, created_by, created_at, case_id) \
             values ($1, $2, $3, $12, $4, $5, $6, $7, $8, $9, $10, $11, $13)",
        )
        .bind(claim.id.uuid())
        .bind(scope.user)
        .bind(scope.team)
        .bind(claim_kind(claim))
        .bind(payload)
        .bind(claim.source_kind.as_str())
        .bind(&claim.source_name)
        .bind(claim.confidence.value())
        .bind(claim.status.as_str())
        .bind(claim.created_by.uuid())
        .bind(claim.created_at)
        .bind(scope.canvas)
        .bind(scope.case)
        .execute(&self.pool)
        .await
        .map_err(|error| StoreError::Io(failed(error)))?;
        Ok(())
    }

    async fn decide_claim(&self, claim: &Claim) -> Result<bool, io::Error> {
        let done = sqlx::query(
            "update identity_claims set status = $2, decided_by = $3, decided_at = $4, \
             decision_note = $5, result_id = $6 where id = $1 and status = 'pending'",
        )
        .bind(claim.id.uuid())
        .bind(claim.status.as_str())
        .bind(claim.decided_by.map(|user| user.uuid()))
        .bind(claim.decided_at)
        .bind(&claim.decision_note)
        .bind(claim.result_id)
        .execute(&self.pool)
        .await
        .map_err(failed)?;
        Ok(done.rows_affected() > 0)
    }
}

const KEY_TOUCH_SECS: i64 = 60;

fn key_of(row: &PgRow) -> Result<ApiKey, io::Error> {
    Ok(ApiKey {
        id: ApiKeyId::from_uuid(uuid_of(row, "id")?),
        user: UserId::from_uuid(uuid_of(row, "user_id")?),
        name: row.try_get("name").map_err(failed)?,
        scope: parsed(row, "scope")?,
        source_kind: source_kind_of(row)?,
        created_at: row.try_get("created_at").map_err(failed)?,
        last_used_at: row.try_get("last_used_at").map_err(failed)?,
        revoked_at: row.try_get("revoked_at").map_err(failed)?,
    })
}

#[async_trait::async_trait]
impl ApiKeyStore for PgRegistry {
    async fn keys(&self, user: UserId) -> Result<Vec<ApiKey>, io::Error> {
        sqlx::query(
            "select id, user_id, name, scope, source_kind, created_at, last_used_at, revoked_at \
             from api_keys where user_id = $1 order by created_at desc",
        )
        .bind(user.uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(key_of)
        .collect()
    }

    async fn insert_key(&self, key: &ApiKey, digest: &[u8]) -> Result<(), StoreError> {
        sqlx::query(
            "insert into api_keys (id, user_id, name, scope, source_kind, digest, created_at) \
             values ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(key.id.uuid())
        .bind(key.user.uuid())
        .bind(&key.name)
        .bind(key.scope.as_str())
        .bind(key.source_kind.as_str())
        .bind(digest)
        .bind(key.created_at)
        .execute(&self.pool)
        .await
        .map_err(|error| stored(error, "mint the key again"))?;
        Ok(())
    }

    async fn revoke_key(
        &self,
        id: ApiKeyId,
        user: UserId,
        now: OffsetDateTime,
    ) -> Result<bool, io::Error> {
        let done = sqlx::query(
            "update api_keys set revoked_at = $3 \
             where id = $1 and user_id = $2 and revoked_at is null",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(failed)?;
        Ok(done.rows_affected() > 0)
    }

    async fn by_key_digest(
        &self,
        digest: &[u8],
        now: OffsetDateTime,
    ) -> Result<Option<(User, ApiKey)>, io::Error> {
        let Some(row) = sqlx::query(
            "select k.id, k.user_id, k.name, k.scope, k.source_kind, k.created_at, \
             k.last_used_at, k.revoked_at, u.id as u_id, u.email as u_email, u.name as u_name, \
             u.created_at as u_created_at \
             from api_keys k join users u on u.id = k.user_id \
             where k.digest = $1 and k.revoked_at is null",
        )
        .bind(digest)
        .fetch_optional(&self.pool)
        .await
        .map_err(failed)?
        else {
            return Ok(None);
        };
        let key = key_of(&row)?;
        let user = user_of(&row, "u_")?;

        let stale = key
            .last_used_at
            .is_none_or(|used| (now - used).whole_seconds() >= KEY_TOUCH_SECS);
        if stale {
            sqlx::query("update api_keys set last_used_at = $2 where id = $1")
                .bind(key.id.uuid())
                .bind(now)
                .execute(&self.pool)
                .await
                .map_err(failed)?;
        }
        Ok(Some((user, key)))
    }
}

fn dismissal_of(row: &PgRow) -> Result<Dismissal, io::Error> {
    Ok(Dismissal {
        id: DismissalId::from_uuid(uuid_of(row, "id")?),
        user: UserId::from_uuid(uuid_of(row, "user_id")?),
        low: EntityId::from_uuid(uuid_of(row, "low_entity")?),
        high: EntityId::from_uuid(uuid_of(row, "high_entity")?),
        basis: row.try_get("basis").map_err(failed)?,
        label: row.try_get("label").map_err(failed)?,
        value: row.try_get("value").map_err(failed)?,
        created_at: row.try_get("created_at").map_err(failed)?,
    })
}

#[async_trait::async_trait]
impl DismissalStore for PgRegistry {
    async fn dismissals(
        &self,
        user: UserId,
        entities: &[EntityId],
    ) -> Result<Vec<Dismissal>, io::Error> {
        let ids: Vec<Uuid> = entities.iter().map(EntityId::uuid).collect();
        sqlx::query(
            "select id, user_id, low_entity, high_entity, basis, label, value, created_at \
             from registry_link_dismissals \
             where user_id = $1 and low_entity = any($2) and high_entity = any($2) \
             order by created_at desc",
        )
        .bind(user.uuid())
        .bind(&ids)
        .fetch_all(&self.pool)
        .await
        .map_err(failed)?
        .iter()
        .map(dismissal_of)
        .collect()
    }

    async fn dismiss(&self, dismissal: &Dismissal) -> Result<(), StoreError> {
        sqlx::query(
            "insert into registry_link_dismissals \
             (id, user_id, low_entity, high_entity, basis, label, value, created_at) \
             values ($1, $2, $3, $4, $5, $6, $7, $8) \
             on conflict (user_id, low_entity, high_entity, basis) do nothing",
        )
        .bind(dismissal.id.uuid())
        .bind(dismissal.user.uuid())
        .bind(dismissal.low.uuid())
        .bind(dismissal.high.uuid())
        .bind(&dismissal.basis)
        .bind(&dismissal.label)
        .bind(&dismissal.value)
        .bind(dismissal.created_at)
        .execute(&self.pool)
        .await
        .map_err(|error| stored(error, "dismiss it again"))?;
        Ok(())
    }

    async fn restore(&self, id: DismissalId, user: UserId) -> Result<bool, io::Error> {
        let done =
            sqlx::query("delete from registry_link_dismissals where id = $1 and user_id = $2")
                .bind(id.uuid())
                .bind(user.uuid())
                .execute(&self.pool)
                .await
                .map_err(failed)?;
        Ok(done.rows_affected() > 0)
    }
}

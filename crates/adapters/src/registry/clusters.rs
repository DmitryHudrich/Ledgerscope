use std::io;

use application::{
    account::StoreError,
    registry::{Cluster, ClusterStore, Member, Operation, Page, Visibility},
};
use domain::{
    account::{Owner, UserId},
    eth::EthAddress,
    registry::{ClusterId, MemberId, OperationId, Scope},
};
use sqlx::{AssertSqlSafe, Postgres, Transaction, postgres::PgRow};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    pg::{
        QueryExt, ResultExt, RowExt, address_bytes, chain_of, chain_param, corrupt,
        scope::{scope_columns, scope_of, seen, viewer_teams, viewer_user},
    },
    registry::{
        PgRegistry, address_of, items_columns, limit,
        operations::{OPERATION_SELECT, insert_operation, operation_of},
        uuids,
    },
};

fn scope_key(scope: Scope) -> Uuid {
    match scope {
        Scope::Global => Uuid::nil(),
        Scope::Owned(Owner::User(user)) => user.uuid(),
        Scope::Owned(Owner::Team(team)) => team.uuid(),
        Scope::Canvas(canvas) => canvas.uuid(),
        Scope::Case(case) => case.uuid(),
    }
}

fn size_of(row: &PgRow) -> Result<u64, io::Error> {
    let raw: i32 = row.got("size")?;
    u64::try_from(raw).map_err(|_| corrupt("cluster size"))
}

pub(super) const CLUSTER_SELECT: &str = "select c.id, c.owner_user_id, c.owner_team_id, c.canvas_id, c.case_id, c.chain_id, c.size, \
     c.created_by, c.created_at, c.updated_at, c.retired_at, c.merged_into from registry_clusters c";

pub(super) fn cluster_of(row: &PgRow) -> Result<Cluster, io::Error> {
    Ok(Cluster {
        id: ClusterId::from_uuid(row.got("id")?),
        scope: scope_of(row)?,
        chain_id: chain_of(row, "chain_id")?,
        size: size_of(row)?,
        created_by: UserId::from_uuid(row.got("created_by")?),
        created_at: row.got("created_at")?,
        updated_at: row.got("updated_at")?,
        retired_at: row.got("retired_at")?,
        merged_into: row
            .got::<Option<Uuid>>("merged_into")?
            .map(ClusterId::from_uuid),
    })
}

const MEMBER_COLUMNS: &str =
    "m.id, m.cluster_id, m.chain_id, m.address, m.heuristic, m.added_by_op, m.added_at";

fn member_of(row: &PgRow) -> Result<Member, io::Error> {
    Ok(Member {
        id: MemberId::from_uuid(row.got("id")?),
        cluster: ClusterId::from_uuid(row.got("cluster_id")?),
        chain_id: chain_of(row, "chain_id")?,
        address: address_of(row, "address")?,
        heuristic: row.parsed("heuristic")?,
        added_by_op: OperationId::from_uuid(row.got("added_by_op")?),
        added_at: row.got("added_at")?,
    })
}

pub(super) async fn recount(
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
    .run(&mut **tx)
    .await?;
    Ok(())
}

pub(super) async fn lock_live(
    tx: &mut Transaction<'static, Postgres>,
    clusters: &[Uuid],
) -> Result<(), StoreError> {
    let locked = sqlx::query(
        "select id from registry_clusters where id = any($1) and retired_at is null for update",
    )
    .bind(clusters)
    .fetch_all(&mut **tx)
    .await
    .pg()?;
    if locked.len() != clusters.len() {
        return Err(StoreError::Conflict(
            "a cluster changed meanwhile, reload it".to_owned(),
        ));
    }
    Ok(())
}

async fn insert_cluster(
    tx: &mut Transaction<'static, Postgres>,
    op: &Operation,
    cluster: &Cluster,
) -> Result<(), StoreError> {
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
    .run(&mut **tx)
    .await?;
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
    .run_unique(
        &mut **tx,
        "some addresses already sit in another cluster of this scope, merge the clusters instead",
    )
    .await?;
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
    .run(&mut **tx)
    .await?;
    Ok(())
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
        .fetch_row(&self.pool, cluster_of)
        .await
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
        .fetch_rows(&self.pool, cluster_of)
        .await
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
        .fetch_rows(&self.pool, member_of)
        .await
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
        .fetch_rows(&self.pool, member_of)
        .await
    }

    async fn create_cluster(
        &self,
        op: &Operation,
        cluster: &Cluster,
        members: &[Member],
    ) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        insert_operation(&mut tx, op).await?;
        insert_cluster(&mut tx, op, cluster).await?;
        insert_members(&mut tx, cluster.scope, members).await?;
        recount(&mut tx, &[cluster.id.uuid()], op.created_at).await?;
        tx.commit().await.pg()?;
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
        tx.commit().await.pg()?;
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
        .run(&mut *tx)
        .await?;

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
        .run(&mut *tx)
        .await?;

        recount(&mut tx, &all, op.created_at).await?;
        tx.commit().await.pg()?;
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
        insert_cluster(&mut tx, op, split).await?;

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
        .run(&mut *tx)
        .await?;
        if moved != addresses.len() as u64 {
            return Err(StoreError::Conflict(
                "some of these addresses are not in the cluster".to_owned(),
            ));
        }

        recount(&mut tx, &[source.uuid(), split.id.uuid()], op.created_at).await?;
        tx.commit().await.pg()?;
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
        .fetch_row(&self.pool, operation_of)
        .await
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
        .fetch_rows(&self.pool, operation_of)
        .await
    }

    async fn revert(&self, op: OperationId, revert: &Operation) -> Result<(), StoreError> {
        self.revert_operation(op, revert).await
    }
}

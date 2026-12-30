use std::io;

use application::{account::StoreError, registry::Operation};
use domain::{
    account::UserId,
    registry::{ClusterId, OperationId},
};
use sqlx::{Postgres, Transaction, postgres::PgRow};
use uuid::Uuid;

use crate::{
    pg::{
        QueryExt, ResultExt, RowExt, array_literal, column,
        scope::{ScopeColumns, scope_columns, scope_of},
    },
    registry::{PgRegistry, clusters::recount, source_kind_of, uuids},
};

pub(super) const OPERATION_SELECT: &str = "select o.id, o.owner_user_id, o.owner_team_id, o.canvas_id, o.case_id, o.kind, o.reason, \
     o.cluster_ids, o.payload, o.actor_id, u.name as actor_name, o.source_kind, o.source_name, \
     o.reverts, o.reverted_by, o.created_at \
     from registry_operations o join users u on u.id = o.actor_id";

pub(super) fn operation_of(row: &PgRow) -> Result<Operation, io::Error> {
    let clusters: Vec<Uuid> = row.got("cluster_ids")?;
    Ok(Operation {
        id: OperationId::from_uuid(row.got("id")?),
        scope: scope_of(row)?,
        kind: row.parsed("kind")?,
        reason: row.got("reason")?,
        clusters: clusters.into_iter().map(ClusterId::from_uuid).collect(),
        payload: row.got("payload")?,
        actor: UserId::from_uuid(row.got("actor_id")?),
        actor_name: row.got("actor_name")?,
        source_kind: source_kind_of(row)?,
        source_name: row.got("source_name")?,
        reverts: row
            .got::<Option<Uuid>>("reverts")?
            .map(OperationId::from_uuid),
        reverted_by: row
            .got::<Option<Uuid>>("reverted_by")?
            .map(OperationId::from_uuid),
        created_at: row.got("created_at")?,
    })
}

pub(super) async fn insert_operations(
    tx: &mut Transaction<'static, Postgres>,
    ops: &[&Operation],
) -> Result<(), StoreError> {
    let scopes: Vec<ScopeColumns> = ops.iter().map(|op| scope_columns(op.scope)).collect();
    sqlx::query(
        "insert into registry_operations (id, owner_user_id, owner_team_id, canvas_id, case_id, \
         kind, reason, cluster_ids, payload, actor_id, source_kind, source_name, reverts, \
         created_at) \
         select t.id, t.owner_user, t.owner_team, t.canvas, t.case_id, t.kind, t.reason, \
         t.clusters::uuid[], t.payload, t.actor, t.source_kind, t.source_name, t.reverts, \
         t.created_at \
         from unnest($1::uuid[], $2::uuid[], $3::uuid[], $4::uuid[], $5::uuid[], $6::text[], \
         $7::text[], $8::text[], $9::jsonb[], $10::uuid[], $11::text[], $12::text[], \
         $13::uuid[], $14::timestamptz[]) \
         as t (id, owner_user, owner_team, canvas, case_id, kind, reason, clusters, payload, \
         actor, source_kind, source_name, reverts, created_at)",
    )
    .bind(column(ops, |op| op.id.uuid()))
    .bind(column(&scopes, |scope| scope.user))
    .bind(column(&scopes, |scope| scope.team))
    .bind(column(&scopes, |scope| scope.canvas))
    .bind(column(&scopes, |scope| scope.case))
    .bind(column(ops, |op| op.kind.as_str()))
    .bind(column(ops, |op| op.reason.clone()))
    .bind(column(ops, |op| {
        array_literal(&uuids(&op.clusters, ClusterId::uuid))
    }))
    .bind(column(ops, |op| op.payload.clone()))
    .bind(column(ops, |op| op.actor.uuid()))
    .bind(column(ops, |op| op.source_kind.as_str()))
    .bind(column(ops, |op| op.source_name.clone()))
    .bind(column(ops, |op| op.reverts.map(|id| id.uuid())))
    .bind(column(ops, |op| op.created_at))
    .run(&mut **tx)
    .await?;
    Ok(())
}

pub(super) async fn insert_operation(
    tx: &mut Transaction<'static, Postgres>,
    op: &Operation,
) -> Result<(), StoreError> {
    insert_operations(tx, &[op]).await
}

impl PgRegistry {
    pub(super) async fn revert_operation(
        &self,
        op: OperationId,
        revert: &Operation,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin().await?;
        let original = op.uuid();
        let row =
            sqlx::query("select reverted_by from registry_operations where id = $1 for update")
                .bind(original)
                .fetch_optional(&mut *tx)
                .await
                .pg()?
                .ok_or_else(|| StoreError::Conflict("the operation is gone".to_owned()))?;
        let reverted_by: Option<Uuid> = row.got("reverted_by")?;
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
        .pg()?;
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
                .run_unique(
                    &mut *tx,
                    "an address moved to another cluster since, it cannot come back",
                )
                .await?;
        }

        recount(&mut tx, &uuids(&revert.clusters, ClusterId::uuid), now).await?;
        tx.commit().await.pg()?;
        Ok(())
    }
}

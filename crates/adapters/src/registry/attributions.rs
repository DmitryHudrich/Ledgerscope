use std::io;

use application::{
    account::StoreError,
    registry::{Attribution, AttributionStore, Created, Operation, Page, Target, Visibility},
};
use domain::{
    account::UserId,
    eth::EthAddress,
    registry::{AttributionId, ClusterId, EntityId, OperationId},
};
use sqlx::{AssertSqlSafe, postgres::PgRow};
use uuid::Uuid;

use crate::{
    pg::{
        QueryExt, ResultExt, RowExt, address_bytes, chain_of, chain_param, column, corrupt,
        scope::{ScopeColumns, scope_columns, scope_of, seen_shared, viewer_teams, viewer_user},
    },
    registry::{
        PgRegistry, address_of,
        clusters::lock_live,
        items_columns, limit,
        operations::{insert_operation, insert_operations},
        provenance_of, uuids,
    },
};

const ATTRIBUTION_COLUMNS: &str = "a.id, a.owner_user_id, a.owner_team_id, a.canvas_id, a.case_id, a.target, a.chain_id, \
     a.address, a.cluster_id, a.entity_id, a.role, a.method, a.source_kind, a.source_name, \
     a.confidence, a.evidence, a.valid_from, a.valid_to, a.created_by, a.created_at, \
     a.added_by_op, a.restored_from";

fn attribution_of(row: &PgRow) -> Result<Attribution, io::Error> {
    let target: String = row.got("target")?;
    let target = match target.as_str() {
        "address" => Target::Address(address_of(row, "address")?),
        "cluster" => Target::Cluster(ClusterId::from_uuid(row.got("cluster_id")?)),
        _ => return Err(corrupt("attribution target")),
    };
    Ok(Attribution {
        id: AttributionId::from_uuid(row.got("id")?),
        scope: scope_of(row)?,
        chain_id: chain_of(row, "chain_id")?,
        target,
        entity: EntityId::from_uuid(row.got("entity_id")?),
        role: row.parsed("role")?,
        provenance: provenance_of(row)?,
        valid_from: row.got("valid_from")?,
        valid_to: row.got("valid_to")?,
        created_by: UserId::from_uuid(row.got("created_by")?),
        created_at: row.got("created_at")?,
        added_by_op: OperationId::from_uuid(row.got("added_by_op")?),
        restored_from: row
            .got::<Option<Uuid>>("restored_from")?
            .map(AttributionId::from_uuid),
    })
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
        .fetch_rows(&self.pool, attribution_of)
        .await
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
        .fetch_rows(&self.pool, |row| {
            Ok((
                ClusterId::from_uuid(row.got("within_cluster")?),
                attribution_of(row)?,
            ))
        })
        .await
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
        .fetch_rows(&self.pool, attribution_of)
        .await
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
        .fetch_row(&self.pool, attribution_of)
        .await
    }

    async fn insert_attributions(&self, created: &[Created]) -> Result<(), StoreError> {
        if created.is_empty() {
            return Ok(());
        }
        let ops: Vec<&Operation> = created.iter().map(|made| &made.operation).collect();
        let rows: Vec<&Attribution> = created.iter().map(|made| &made.attribution).collect();
        let scopes: Vec<ScopeColumns> = rows.iter().map(|row| scope_columns(row.scope)).collect();
        let chains = rows
            .iter()
            .map(|row| chain_param(row.chain_id))
            .collect::<Result<Vec<_>, _>>()?;
        let clusters = column(&rows, |row| match row.target {
            Target::Address(_) => None,
            Target::Cluster(cluster) => Some(cluster.uuid()),
        });
        let mut live: Vec<Uuid> = clusters.iter().flatten().copied().collect();
        live.sort();
        live.dedup();

        let mut tx = self.begin().await?;
        insert_operations(&mut tx, &ops).await?;
        if !live.is_empty() {
            lock_live(&mut tx, &live).await?;
        }
        sqlx::query(
            "insert into registry_attributions (id, owner_user_id, owner_team_id, canvas_id, \
             case_id, target, chain_id, address, cluster_id, entity_id, role, method, \
             source_kind, source_name, confidence, evidence, valid_from, valid_to, created_by, \
             created_at, added_by_op) \
             select * from unnest($1::uuid[], $2::uuid[], $3::uuid[], $4::uuid[], $5::uuid[], \
             $6::text[], $7::bigint[], $8::bytea[], $9::uuid[], $10::uuid[], $11::text[], \
             $12::text[], $13::text[], $14::text[], $15::real[], $16::text[], \
             $17::timestamptz[], $18::timestamptz[], $19::uuid[], $20::timestamptz[], \
             $21::uuid[])",
        )
        .bind(column(&rows, |row| row.id.uuid()))
        .bind(column(&scopes, |scope| scope.user))
        .bind(column(&scopes, |scope| scope.team))
        .bind(column(&scopes, |scope| scope.canvas))
        .bind(column(&scopes, |scope| scope.case))
        .bind(column(&rows, |row| match row.target {
            Target::Address(_) => "address",
            Target::Cluster(_) => "cluster",
        }))
        .bind(chains)
        .bind(column(&rows, |row| match &row.target {
            Target::Address(address) => Some(address_bytes(address)),
            Target::Cluster(_) => None,
        }))
        .bind(clusters)
        .bind(column(&rows, |row| row.entity.uuid()))
        .bind(column(&rows, |row| row.role.as_str()))
        .bind(column(&rows, |row| row.provenance.method.as_str()))
        .bind(column(&rows, |row| row.provenance.source_kind.as_str()))
        .bind(column(&rows, |row| row.provenance.source_name.clone()))
        .bind(column(&rows, |row| row.provenance.confidence.value()))
        .bind(column(&rows, |row| row.provenance.evidence.clone()))
        .bind(column(&rows, |row| row.valid_from))
        .bind(column(&rows, |row| row.valid_to))
        .bind(column(&rows, |row| row.created_by.uuid()))
        .bind(column(&rows, |row| row.created_at))
        .bind(column(&rows, |row| row.added_by_op.uuid()))
        .run(&mut *tx)
        .await?;
        tx.commit().await.pg()?;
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
        .run(&mut *tx)
        .await?;
        if done == 0 {
            return Err(StoreError::Conflict(
                "the attribution is already retired".to_owned(),
            ));
        }
        tx.commit().await.pg()?;
        Ok(())
    }
}

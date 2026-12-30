use std::io;

use application::{
    account::StoreError,
    registry::{Claim, ClaimPayload, ClaimStore, Page, Visibility},
};
use domain::{
    account::UserId,
    registry::{ClaimId, ClaimStatus},
};
use serde_json::Value;
use sqlx::{AssertSqlSafe, postgres::PgRow};
use uuid::Uuid;

use crate::{
    pg::{
        QueryExt, RowExt, corrupt,
        scope::{scope_columns, scope_of, seen, viewer_teams, viewer_user},
    },
    registry::{PgRegistry, confidence_of, limit, source_kind_of},
};

const CLAIM_SELECT: &str = "select c.id, c.owner_user_id, c.owner_team_id, c.canvas_id, c.case_id, c.payload, \
     c.source_kind, c.source_name, c.confidence, c.status, c.created_by, c.created_at, \
     c.decided_by, c.decided_at, c.decision_note, c.result_id from identity_claims c";

fn claim_of(row: &PgRow) -> Result<Claim, io::Error> {
    let payload: Value = row.got("payload")?;
    Ok(Claim {
        id: ClaimId::from_uuid(row.got("id")?),
        scope: scope_of(row)?,
        payload: serde_json::from_value(payload).map_err(|_| corrupt("claim payload"))?,
        source_kind: source_kind_of(row)?,
        source_name: row.got("source_name")?,
        confidence: confidence_of(row)?,
        status: row.parsed("status")?,
        created_by: UserId::from_uuid(row.got("created_by")?),
        created_at: row.got("created_at")?,
        decided_by: row
            .got::<Option<Uuid>>("decided_by")?
            .map(UserId::from_uuid),
        decided_at: row.got("decided_at")?,
        decision_note: row.got("decision_note")?,
        result_id: row.got("result_id")?,
    })
}

fn claim_kind(claim: &Claim) -> &'static str {
    match claim.payload {
        ClaimPayload::Attribution(_) => "attribution",
        ClaimPayload::Fact(_) => "fact",
        ClaimPayload::Relation(_) => "relation",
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
        .fetch_rows(&self.pool, claim_of)
        .await
    }

    async fn claim(&self, id: ClaimId, visible: &Visibility) -> Result<Option<Claim>, io::Error> {
        sqlx::query(AssertSqlSafe(format!(
            "{CLAIM_SELECT} where c.id = $3 and {}",
            seen("c", 1, 2)
        )))
        .bind(viewer_user(visible))
        .bind(viewer_teams(visible))
        .bind(id.uuid())
        .fetch_row(&self.pool, claim_of)
        .await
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
        .run(&self.pool)
        .await?;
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
        .run(&self.pool)
        .await?;
        Ok(done > 0)
    }
}

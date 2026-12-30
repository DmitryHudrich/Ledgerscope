use std::io;

use application::{
    account::StoreError,
    registry::{Dismissal, DismissalStore},
};
use domain::{
    account::UserId,
    registry::{DismissalId, EntityId},
};
use sqlx::postgres::PgRow;
use uuid::Uuid;

use crate::{
    pg::{QueryExt, RowExt},
    registry::PgRegistry,
};

fn dismissal_of(row: &PgRow) -> Result<Dismissal, io::Error> {
    Ok(Dismissal {
        id: DismissalId::from_uuid(row.got("id")?),
        user: UserId::from_uuid(row.got("user_id")?),
        low: EntityId::from_uuid(row.got("low_entity")?),
        high: EntityId::from_uuid(row.got("high_entity")?),
        basis: row.got("basis")?,
        label: row.got("label")?,
        value: row.got("value")?,
        created_at: row.got("created_at")?,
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
        .fetch_rows(&self.pool, dismissal_of)
        .await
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
        .run_unique(&self.pool, "dismiss it again")
        .await?;
        Ok(())
    }

    async fn restore(&self, id: DismissalId, user: UserId) -> Result<bool, io::Error> {
        let done =
            sqlx::query("delete from registry_link_dismissals where id = $1 and user_id = $2")
                .bind(id.uuid())
                .bind(user.uuid())
                .run(&self.pool)
                .await?;
        Ok(done > 0)
    }
}

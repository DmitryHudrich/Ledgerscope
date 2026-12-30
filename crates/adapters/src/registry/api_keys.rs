use std::io;

use application::{
    account::{StoreError, User},
    registry::{ApiKey, ApiKeyStore},
};
use domain::{account::UserId, registry::ApiKeyId};
use sqlx::postgres::PgRow;
use time::OffsetDateTime;

use crate::{
    account::postgres::users::user_of,
    pg::{QueryExt, ResultExt, RowExt},
    registry::{PgRegistry, source_kind_of},
};

const KEY_TOUCH_SECS: i64 = 60;

fn key_of(row: &PgRow) -> Result<ApiKey, io::Error> {
    Ok(ApiKey {
        id: ApiKeyId::from_uuid(row.got("id")?),
        user: UserId::from_uuid(row.got("user_id")?),
        name: row.got("name")?,
        scope: row.parsed("scope")?,
        source_kind: source_kind_of(row)?,
        created_at: row.got("created_at")?,
        last_used_at: row.got("last_used_at")?,
        revoked_at: row.got("revoked_at")?,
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
        .fetch_rows(&self.pool, key_of)
        .await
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
        .run_unique(&self.pool, "mint the key again")
        .await?;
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
        .run(&self.pool)
        .await?;
        Ok(done > 0)
    }

    async fn revoke_named(
        &self,
        name: &str,
        user: UserId,
        now: OffsetDateTime,
    ) -> Result<u64, io::Error> {
        sqlx::query(
            "update api_keys set revoked_at = $3 \
             where name = $1 and user_id = $2 and revoked_at is null",
        )
        .bind(name)
        .bind(user.uuid())
        .bind(now)
        .run(&self.pool)
        .await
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
        .pg()?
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
                .run(&self.pool)
                .await?;
        }
        Ok(Some((user, key)))
    }
}

use std::io;

use application::account::{SessionStore, User};
use domain::account::UserId;
use time::OffsetDateTime;

use crate::{
    account::{PgAccounts, postgres::users::user_of},
    pg::QueryExt,
};

#[async_trait::async_trait]
impl SessionStore for PgAccounts {
    async fn insert(
        &self,
        digest: &[u8],
        user: UserId,
        expires_at: OffsetDateTime,
    ) -> Result<(), io::Error> {
        sqlx::query("insert into sessions (digest, user_id, expires_at) values ($1, $2, $3)")
            .bind(digest)
            .bind(user.uuid())
            .bind(expires_at)
            .run(&self.pool)
            .await?;
        Ok(())
    }

    async fn user(&self, digest: &[u8], now: OffsetDateTime) -> Result<Option<User>, io::Error> {
        sqlx::query(
            "select u.id, u.email, u.name, u.created_at from sessions s \
             join users u on u.id = s.user_id where s.digest = $1 and s.expires_at > $2",
        )
        .bind(digest)
        .bind(now)
        .fetch_row(&self.pool, |row| user_of(row, ""))
        .await
    }

    async fn delete(&self, digest: &[u8]) -> Result<(), io::Error> {
        sqlx::query("delete from sessions where digest = $1")
            .bind(digest)
            .run(&self.pool)
            .await?;
        Ok(())
    }

    async fn delete_all(&self, user: UserId) -> Result<(), io::Error> {
        sqlx::query("delete from sessions where user_id = $1")
            .bind(user.uuid())
            .run(&self.pool)
            .await?;
        Ok(())
    }

    async fn purge_expired(&self, now: OffsetDateTime) -> Result<u64, io::Error> {
        Ok(sqlx::query("delete from sessions where expires_at <= $1")
            .bind(now)
            .run(&self.pool)
            .await?)
    }
}

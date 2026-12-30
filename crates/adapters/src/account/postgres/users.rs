use std::io;

use application::account::{Credentials, StoreError, User, UserStore};
use domain::{
    account::{DisplayName, Email, UserId},
    eth::Currency,
};
use sqlx::postgres::PgRow;

use crate::{
    account::PgAccounts,
    pg::{QueryExt, ResultExt, RowExt, corrupt},
};

pub(crate) fn user_of(row: &PgRow, prefix: &str) -> Result<User, io::Error> {
    let column = |name: &str| format!("{prefix}{name}");
    let email: String = row.got(column("email").as_str())?;
    let name: String = row.got(column("name").as_str())?;
    Ok(User {
        id: UserId::from_uuid(row.got(column("id").as_str())?),
        email: Email::parse(&email).map_err(|_| corrupt("email"))?,
        name: DisplayName::parse(&name).map_err(|_| corrupt("user name"))?,
        created_at: row.got(column("created_at").as_str())?,
    })
}

fn credentials_from(row: &PgRow) -> Result<Credentials, io::Error> {
    Ok(Credentials {
        user: user_of(row, "")?,
        password_hash: row.got("password_hash")?,
    })
}

#[async_trait::async_trait]
impl UserStore for PgAccounts {
    async fn insert(&self, user: &User, password_hash: &str) -> Result<(), StoreError> {
        sqlx::query(
            "insert into users (id, email, name, password_hash, created_at) values ($1, $2, $3, $4, $5)",
        )
        .bind(user.id.uuid())
        .bind(user.email.as_str())
        .bind(user.name.as_str())
        .bind(password_hash)
        .bind(user.created_at)
        .run_unique(&self.pool, "an account with this email already exists")
        .await?;
        Ok(())
    }

    async fn credentials(&self, email: &Email) -> Result<Option<Credentials>, io::Error> {
        sqlx::query("select id, email, name, created_at, password_hash from users where email = $1")
            .bind(email.as_str())
            .fetch_row(&self.pool, credentials_from)
            .await
    }

    async fn credentials_of(&self, id: UserId) -> Result<Option<Credentials>, io::Error> {
        sqlx::query("select id, email, name, created_at, password_hash from users where id = $1")
            .bind(id.uuid())
            .fetch_row(&self.pool, credentials_from)
            .await
    }

    async fn by_email(&self, email: &Email) -> Result<Option<User>, io::Error> {
        sqlx::query("select id, email, name, created_at from users where email = $1")
            .bind(email.as_str())
            .fetch_row(&self.pool, |row| user_of(row, ""))
            .await
    }

    async fn rename(&self, id: UserId, name: &DisplayName) -> Result<(), io::Error> {
        sqlx::query("update users set name = $2, updated_at = now() where id = $1")
            .bind(id.uuid())
            .bind(name.as_str())
            .run(&self.pool)
            .await?;
        Ok(())
    }

    async fn currency(&self, id: UserId) -> Result<Option<Currency>, io::Error> {
        let row = sqlx::query("select currency from users where id = $1")
            .bind(id.uuid())
            .fetch_optional(&self.pool)
            .await
            .pg()?;
        let Some(row) = row else {
            return Ok(None);
        };
        let code: Option<String> = row.got("currency")?;
        code.map(|code| code.parse().map_err(io::Error::other))
            .transpose()
    }

    async fn set_currency(&self, id: UserId, currency: Option<Currency>) -> Result<(), io::Error> {
        sqlx::query("update users set currency = $2, updated_at = now() where id = $1")
            .bind(id.uuid())
            .bind(currency.map(|currency| currency.to_string()))
            .run(&self.pool)
            .await?;
        Ok(())
    }

    async fn set_password_hash(&self, id: UserId, password_hash: &str) -> Result<(), io::Error> {
        sqlx::query("update users set password_hash = $2, updated_at = now() where id = $1")
            .bind(id.uuid())
            .bind(password_hash)
            .run(&self.pool)
            .await?;
        Ok(())
    }
}

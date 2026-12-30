pub(crate) mod scope;

use std::{fmt::Display, future::Future, io, str::FromStr};

use application::account::StoreError;
use domain::eth::EthAddress;
use sqlx::{
    Decode, Executor, Postgres, Row, Type,
    postgres::{PgArguments, PgRow},
    query::Query,
};
use uuid::Uuid;

pub(crate) fn failed(error: sqlx::Error) -> io::Error {
    io::Error::other(format!("postgres: {error}"))
}

pub(crate) fn corrupt(what: impl Display) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("postgres holds a broken {what}"),
    )
}

fn stored(error: sqlx::Error, conflict: &str) -> StoreError {
    match &error {
        sqlx::Error::Database(database) if database.is_unique_violation() => {
            StoreError::Conflict(conflict.to_owned())
        }
        _ => StoreError::Io(failed(error)),
    }
}

pub(crate) fn chain_param(chain_id: u64) -> Result<i64, io::Error> {
    i64::try_from(chain_id)
        .map_err(|_| io::Error::other(format!("chain {chain_id} does not fit postgres")))
}

pub(crate) fn chain_of(row: &PgRow, column: &str) -> Result<u64, io::Error> {
    let raw: i64 = row.got(column)?;
    u64::try_from(raw).map_err(|_| corrupt("chain id"))
}

pub(crate) fn address_bytes(address: &EthAddress) -> Vec<u8> {
    address.address().as_slice().to_vec()
}

pub(crate) fn column<T, V>(rows: &[T], value: impl Fn(&T) -> V) -> Vec<V> {
    rows.iter().map(value).collect()
}

pub(crate) fn array_literal(ids: &[Uuid]) -> String {
    let ids: Vec<String> = ids.iter().map(Uuid::to_string).collect();
    format!("{{{}}}", ids.join(","))
}

pub(crate) trait ResultExt<T> {
    fn pg(self) -> Result<T, io::Error>;
}

impl<T> ResultExt<T> for Result<T, sqlx::Error> {
    fn pg(self) -> Result<T, io::Error> {
        self.map_err(failed)
    }
}

pub(crate) trait RowExt {
    fn got<'r, T>(&'r self, column: &str) -> Result<T, io::Error>
    where
        T: Decode<'r, Postgres> + Type<Postgres>;

    fn parsed<T: FromStr>(&self, column: &str) -> Result<T, io::Error>;

    fn parsed_opt<T: FromStr>(&self, column: &str) -> Result<Option<T>, io::Error>;
}

impl RowExt for PgRow {
    fn got<'r, T>(&'r self, column: &str) -> Result<T, io::Error>
    where
        T: Decode<'r, Postgres> + Type<Postgres>,
    {
        self.try_get(column).pg()
    }

    fn parsed<T: FromStr>(&self, column: &str) -> Result<T, io::Error> {
        let raw: String = self.got(column)?;
        raw.parse().map_err(|_| corrupt(column))
    }

    fn parsed_opt<T: FromStr>(&self, column: &str) -> Result<Option<T>, io::Error> {
        let raw: Option<String> = self.got(column)?;
        raw.map(|raw| raw.parse().map_err(|_| corrupt(column)))
            .transpose()
    }
}

pub(crate) trait QueryExt<'q>: Sized {
    fn run<'e, 'c: 'e, E>(self, executor: E) -> impl Future<Output = Result<u64, io::Error>> + Send
    where
        'q: 'e,
        E: Executor<'c, Database = Postgres> + 'e;

    fn run_unique<'e, 'c: 'e, E>(
        self,
        executor: E,
        conflict: &str,
    ) -> impl Future<Output = Result<u64, StoreError>> + Send
    where
        'q: 'e,
        E: Executor<'c, Database = Postgres> + 'e;

    fn fetch_rows<'e, 'c: 'e, E, T, F>(
        self,
        executor: E,
        read: F,
    ) -> impl Future<Output = Result<Vec<T>, io::Error>> + Send
    where
        'q: 'e,
        E: Executor<'c, Database = Postgres> + 'e,
        F: Fn(&PgRow) -> Result<T, io::Error> + Send;

    fn fetch_row<'e, 'c: 'e, E, T, F>(
        self,
        executor: E,
        read: F,
    ) -> impl Future<Output = Result<Option<T>, io::Error>> + Send
    where
        'q: 'e,
        E: Executor<'c, Database = Postgres> + 'e,
        F: Fn(&PgRow) -> Result<T, io::Error> + Send;
}

impl<'q> QueryExt<'q> for Query<'q, Postgres, PgArguments> {
    async fn run<'e, 'c: 'e, E>(self, executor: E) -> Result<u64, io::Error>
    where
        'q: 'e,
        E: Executor<'c, Database = Postgres> + 'e,
    {
        Ok(self.execute(executor).await.pg()?.rows_affected())
    }

    async fn run_unique<'e, 'c: 'e, E>(self, executor: E, conflict: &str) -> Result<u64, StoreError>
    where
        'q: 'e,
        E: Executor<'c, Database = Postgres> + 'e,
    {
        match self.execute(executor).await {
            Ok(done) => Ok(done.rows_affected()),
            Err(error) => Err(stored(error, conflict)),
        }
    }

    async fn fetch_rows<'e, 'c: 'e, E, T, F>(
        self,
        executor: E,
        read: F,
    ) -> Result<Vec<T>, io::Error>
    where
        'q: 'e,
        E: Executor<'c, Database = Postgres> + 'e,
        F: Fn(&PgRow) -> Result<T, io::Error> + Send,
    {
        self.fetch_all(executor)
            .await
            .pg()?
            .iter()
            .map(read)
            .collect()
    }

    async fn fetch_row<'e, 'c: 'e, E, T, F>(
        self,
        executor: E,
        read: F,
    ) -> Result<Option<T>, io::Error>
    where
        'q: 'e,
        E: Executor<'c, Database = Postgres> + 'e,
        F: Fn(&PgRow) -> Result<T, io::Error> + Send,
    {
        self.fetch_optional(executor)
            .await
            .pg()?
            .as_ref()
            .map(read)
            .transpose()
    }
}

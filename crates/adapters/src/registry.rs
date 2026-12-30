mod api_keys;
mod attributions;
mod categories;
mod claims;
mod clusters;
mod dismissals;
mod entities;
mod identity;
mod operations;

use std::io;

use application::registry::{Page, Provenance};
use domain::{
    eth::{EthAddress, SourceKind},
    registry::Confidence,
};
use sqlx::{PgPool, Postgres, Transaction, postgres::PgRow};
use uuid::Uuid;

use crate::pg::{ResultExt, RowExt, address_bytes, chain_param, corrupt};

#[derive(Clone)]
pub struct PgRegistry {
    pool: PgPool,
}

impl PgRegistry {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    async fn begin(&self) -> Result<Transaction<'static, Postgres>, io::Error> {
        self.pool.begin().await.pg()
    }
}

fn source_kind_of(row: &PgRow) -> Result<SourceKind, io::Error> {
    let raw: String = row.got("source_kind")?;
    SourceKind::parse(&raw).ok_or_else(|| corrupt("source kind"))
}

fn confidence_of(row: &PgRow) -> Result<Confidence, io::Error> {
    let raw: f32 = row.got("confidence")?;
    Confidence::parse(raw).map_err(|_| corrupt("confidence"))
}

fn provenance_of(row: &PgRow) -> Result<Provenance, io::Error> {
    Ok(Provenance {
        method: row.parsed("method")?,
        source_kind: source_kind_of(row)?,
        source_name: row.got("source_name")?,
        confidence: confidence_of(row)?,
        evidence: row.got("evidence")?,
    })
}

fn address_of(row: &PgRow, column: &str) -> Result<EthAddress, io::Error> {
    let raw: Vec<u8> = row.got(column)?;
    EthAddress::try_from(raw).map_err(|_| corrupt("registry address"))
}

fn limit(page: &Page) -> i64 {
    i64::try_from(page.fetch()).unwrap_or(i64::MAX)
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

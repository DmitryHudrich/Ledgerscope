use std::{collections::HashMap, io};

use application::eth::{FxStore, PriceStore, StoredPrice};
use domain::eth::{Currency, Fixed, FxRate, PricePoint, UsdPrice};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::{ClickhouseTxRepository, quoted};

pub const PRICES_TABLE: &str = "prices";
pub const FX_TABLE: &str = "fx_rates";

pub const QUOTE_SCHEMAS: [&str; 2] = [
    "CREATE TABLE IF NOT EXISTS prices (
    chain_id UInt64,
    asset String,
    bucket UInt64,
    usd String,
    priced_at UInt64,
    confidence_bps Nullable(UInt16),
    source LowCardinality(String),
    checked_at UInt64
) ENGINE = ReplacingMergeTree(checked_at) ORDER BY (chain_id, asset, bucket)",
    "CREATE TABLE IF NOT EXISTS fx_rates (
    currency LowCardinality(String),
    day UInt32,
    per_usd String,
    published UInt32,
    source LowCardinality(String)
) ENGINE = ReplacingMergeTree ORDER BY (currency, day)",
];

#[derive(Serialize, Deserialize)]
struct PriceRow {
    chain_id: u64,
    asset: String,
    bucket: u64,
    usd: String,
    priced_at: u64,
    confidence_bps: Option<u16>,
    source: String,
    checked_at: u64,
}

#[derive(Serialize, Deserialize)]
struct RateRow {
    currency: String,
    day: u32,
    per_usd: String,
    published: u32,
    source: String,
}

fn broken(what: &str) -> io::Error {
    io::Error::other(format!("clickhouse holds a broken {what}"))
}

fn lines<T: Serialize>(rows: impl Iterator<Item = T>) -> Result<String, io::Error> {
    let mut body = String::new();
    for row in rows {
        body.push_str(&serde_json::to_string(&row)?);
        body.push('\n');
    }
    Ok(body)
}

impl ClickhouseTxRepository {
    async fn insert_quotes(&self, table: &str, body: String) -> Result<(), io::Error> {
        if body.is_empty() {
            return Ok(());
        }
        self.execute(&format!("INSERT INTO {table} FORMAT JSONEachRow"), body)
            .await?;
        Ok(())
    }

    async fn quote_rows<T: DeserializeOwned>(&self, query: &str) -> Result<Vec<T>, io::Error> {
        self.rows(query).await
    }
}

#[async_trait::async_trait]
impl PriceStore for ClickhouseTxRepository {
    async fn prices(
        &self,
        chain_id: u64,
        wanted: &[PricePoint],
    ) -> Result<HashMap<PricePoint, StoredPrice>, io::Error> {
        if wanted.is_empty() {
            return Ok(HashMap::new());
        }
        let mut points: HashMap<(String, u64), &PricePoint> = wanted
            .iter()
            .map(|point| ((point.asset.to_string(), point.bucket), point))
            .collect();
        let keys = points
            .keys()
            .map(|(asset, bucket)| format!("({},{bucket})", quoted([asset.clone()].into_iter())))
            .collect::<Vec<_>>()
            .join(",");
        let rows: Vec<PriceRow> = self
            .quote_rows(&format!(
                "SELECT * FROM {PRICES_TABLE} FINAL \
                 WHERE chain_id = {chain_id} AND (asset, bucket) IN ({keys})"
            ))
            .await?;

        rows.into_iter()
            .filter_map(|row| {
                let point = points.remove(&(row.asset.clone(), row.bucket))?;
                Some((point, row))
            })
            .map(|(point, row)| {
                let price = if row.usd.is_empty() {
                    None
                } else {
                    Some(UsdPrice {
                        usd: row.usd.parse::<Fixed>().map_err(|_| broken("price"))?,
                        at: row.priced_at,
                        confidence_bps: row.confidence_bps,
                        source: row.source,
                    })
                };
                Ok((
                    point.clone(),
                    StoredPrice {
                        price,
                        checked_at: row.checked_at,
                    },
                ))
            })
            .collect()
    }

    async fn remember_prices(
        &self,
        chain_id: u64,
        prices: &[(PricePoint, StoredPrice)],
    ) -> Result<(), io::Error> {
        let body = lines(prices.iter().map(|(point, stored)| {
            let price = stored.price.as_ref();
            PriceRow {
                chain_id,
                asset: point.asset.to_string(),
                bucket: point.bucket,
                usd: price.map(|price| price.usd.to_string()).unwrap_or_default(),
                priced_at: price.map(|price| price.at).unwrap_or_default(),
                confidence_bps: price.and_then(|price| price.confidence_bps),
                source: price.map(|price| price.source.clone()).unwrap_or_default(),
                checked_at: stored.checked_at,
            }
        }))?;
        self.insert_quotes(PRICES_TABLE, body).await
    }
}

#[async_trait::async_trait]
impl FxStore for ClickhouseTxRepository {
    async fn rates(
        &self,
        currency: Currency,
        days: &[u32],
    ) -> Result<HashMap<u32, FxRate>, io::Error> {
        if days.is_empty() {
            return Ok(HashMap::new());
        }
        let wanted = days
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let rows: Vec<RateRow> = self
            .quote_rows(&format!(
                "SELECT * FROM {FX_TABLE} FINAL \
                 WHERE currency = '{currency}' AND day IN ({wanted})"
            ))
            .await?;
        rows.into_iter()
            .map(|row| {
                Ok((
                    row.day,
                    FxRate {
                        day: row.day,
                        per_usd: row.per_usd.parse().map_err(|_| broken("exchange rate"))?,
                        published: row.published,
                        source: row.source,
                    },
                ))
            })
            .collect()
    }

    async fn remember_rates(&self, currency: Currency, rates: &[FxRate]) -> Result<(), io::Error> {
        let body = lines(rates.iter().map(|rate| RateRow {
            currency: currency.to_string(),
            day: rate.day,
            per_usd: rate.per_usd.to_string(),
            published: rate.published,
            source: rate.source.clone(),
        }))?;
        self.insert_quotes(FX_TABLE, body).await
    }
}

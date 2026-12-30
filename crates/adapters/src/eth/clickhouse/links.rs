use std::io;

use alloy_primitives::{TxHash, hex};
use application::crossings::{CrossingKey, CrossingStore};
use serde::{Deserialize, Serialize};

use super::{ClickhouseTxRepository, quoted};

const LINKS_TABLE: &str = "bridge_links";

pub const LINKS_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS bridge_links (
    protocol LowCardinality(String),
    order_id String,
    side LowCardinality(String),
    chain_id UInt64,
    tx_hash String
) ENGINE = ReplacingMergeTree ORDER BY (protocol, order_id, side, chain_id)";

#[derive(Serialize)]
struct LinkRow {
    protocol: &'static str,
    order_id: String,
    side: &'static str,
    chain_id: u64,
    tx_hash: String,
}

#[derive(Deserialize)]
struct FoundRow {
    tx_hash: String,
}

fn one(value: &str) -> String {
    quoted(std::iter::once(value.to_owned()))
}

#[async_trait::async_trait]
impl CrossingStore for ClickhouseTxRepository {
    async fn known(&self, key: &CrossingKey) -> Result<Option<TxHash>, io::Error> {
        let rows: Vec<FoundRow> = self
            .rows(&format!(
                "SELECT tx_hash FROM {LINKS_TABLE} FINAL WHERE protocol = {} AND order_id = {} \
                 AND side = {} AND chain_id = {} LIMIT 1",
                one(key.order.protocol),
                one(&hex::encode(key.order.id)),
                one(key.side.as_str()),
                key.chain
            ))
            .await?;
        rows.first()
            .map(|row| {
                row.tx_hash.parse().map_err(|error| {
                    io::Error::other(format!("clickhouse holds a broken crossing: {error}"))
                })
            })
            .transpose()
    }

    async fn remember(&self, key: &CrossingKey, tx: &TxHash) -> Result<(), io::Error> {
        self.insert_rows(
            LINKS_TABLE,
            [LinkRow {
                protocol: key.order.protocol,
                order_id: hex::encode(key.order.id),
                side: key.side.as_str(),
                chain_id: key.chain,
                tx_hash: tx.to_string(),
            }],
        )
        .await
    }
}

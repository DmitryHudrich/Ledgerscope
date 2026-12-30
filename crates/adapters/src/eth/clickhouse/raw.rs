use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io,
};

use futures::{StreamExt, TryStreamExt};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{BLOCKS_TABLE, ClickhouseTxRepository};
use crate::eth::NodeData;
use crate::eth::raw::{RawBlock, RawFilter, RawPage, RawRow, RawTransaction, StoredRanges, tx_key};

pub(super) const RAW_BLOCKS_TABLE: &str = "raw_blocks";
pub(super) const RAW_TXS_TABLE: &str = "raw_txs";
pub(super) const RAW_TRACES_TABLE: &str = "raw_traces";
pub(super) const NODE_DATA_TABLE: &str = "node_data";
const BLOCKS_PER_INSERT: usize = 100;
const TRACED_BLOCKS_IN_FLIGHT: usize = 4;
const MAX_RANGES: usize = 2000;

pub(super) const RAW_SCHEMAS: [&str; 4] = [
    "CREATE TABLE IF NOT EXISTS raw_blocks (
    chain_id UInt64,
    block_number UInt64,
    header String CODEC(ZSTD(3))
) ENGINE = ReplacingMergeTree ORDER BY (chain_id, block_number)",
    "CREATE TABLE IF NOT EXISTS raw_txs (
    chain_id UInt64,
    block_number UInt64,
    tx_index UInt32,
    tx_hash String,
    tx String CODEC(ZSTD(3)),
    receipt String CODEC(ZSTD(3)),
    INDEX raw_txs_hash tx_hash TYPE bloom_filter GRANULARITY 4
) ENGINE = ReplacingMergeTree ORDER BY (chain_id, block_number, tx_index)",
    "CREATE TABLE IF NOT EXISTS raw_traces (
    chain_id UInt64,
    block_number UInt64,
    trace String CODEC(ZSTD(3))
) ENGINE = ReplacingMergeTree ORDER BY (chain_id, block_number)",
    "CREATE TABLE IF NOT EXISTS node_data (
    chain_id UInt64,
    node String,
    checked_at UInt32,
    head UInt64,
    known UInt8,
    served UInt8,
    earliest Array(UInt64)
) ENGINE = ReplacingMergeTree(checked_at) ORDER BY (chain_id, node)",
];

#[derive(Serialize)]
struct HeaderRow {
    block_number: u64,
    header: String,
}

#[derive(Serialize)]
struct RawTxRow<'a> {
    block_number: u64,
    tx_index: u32,
    tx_hash: &'a str,
    tx: String,
    receipt: String,
}

#[derive(Serialize)]
struct TraceRow {
    block_number: u64,
    trace: String,
}

#[derive(Serialize, Deserialize)]
struct NodeDataRow {
    node: String,
    checked_at: u64,
    head: u64,
    known: u8,
    served: u8,
    earliest: Vec<u64>,
}

#[derive(Deserialize)]
struct IslandRow {
    from_block: u64,
    to_block: u64,
}

#[derive(Deserialize)]
struct NumberRow {
    block_number: u64,
}

#[derive(Deserialize)]
struct FoundRow {
    block_number: u64,
    tx_index: u32,
    tx: String,
    receipt: String,
}

#[derive(Deserialize)]
struct PageRow {
    block_number: u64,
    tx_index: u32,
    tx_hash: String,
    tx: String,
    receipt: String,
}

#[derive(Deserialize)]
struct HeaderText {
    block_number: u64,
    header: String,
}

#[derive(Deserialize)]
struct TotalRow {
    value: u64,
}

const EVM_PARTIES: [&str; 2] = [
    "lower(JSONExtractString(tx, 'from'))",
    "lower(JSONExtractString(tx, 'to'))",
];

const TRON_PARTIES: [&str; 5] = [
    "owner_address",
    "to_address",
    "receiver_address",
    "account_address",
    "contract_address",
];

fn listed_hashes(hashes: &[String]) -> Vec<String> {
    hashes
        .iter()
        .map(|hash| tx_key(hash))
        .filter(|key| key.len() == 64 && key.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .map(|key| format!("'{key}'"))
        .collect()
}

fn party_condition(address: &str) -> Option<String> {
    let hex = tx_key(address);
    let plain = |text: &str| text.bytes().all(|byte| byte.is_ascii_hexdigit());
    if !plain(&hex) {
        return None;
    }
    let (values, matched): (Vec<String>, String) = match hex.len() {
        40 => (
            EVM_PARTIES.iter().map(|party| (*party).to_owned()).collect(),
            format!("'0x{hex}'"),
        ),
        42 => (
            TRON_PARTIES
                .iter()
                .map(|field| {
                    format!(
                        "lower(JSONExtractString(tx, 'raw_data', 'contract', 1, 'parameter', 'value', '{field}'))"
                    )
                })
                .collect(),
            format!("'{hex}'"),
        ),
        _ => return None,
    };
    let any: Vec<String> = values
        .iter()
        .map(|value| format!("{value} = {matched}"))
        .collect();
    Some(format!("({})", any.join(" OR ")))
}

#[derive(Deserialize)]
struct TextRow {
    text: String,
}

fn lenient(text: String) -> Value {
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}

struct Wanted {
    blocks: String,
    txs: String,
}

#[derive(Deserialize)]
struct TraceText {
    place: u64,
    hash: String,
    text: String,
}

fn trace_query(chain_id: u64, block: u64, txs: &[(&str, u32)]) -> String {
    let keys: Vec<String> = txs.iter().map(|(key, _)| (*key).to_owned()).collect();
    let mut keys = listed_hashes(&keys);
    if keys.is_empty() {
        keys.push("''".to_owned());
    }
    let positions: Vec<String> = txs
        .iter()
        .map(|(_, index)| (u64::from(*index) + 1).to_string())
        .collect();
    format!(
        "SELECT place, hash, text FROM ( \
             SELECT found.1 AS place, found.2 AS text, \
                 replaceOne(lower(JSONExtractString(found.2, 'txHash')), '0x', '') AS hash \
             FROM ( \
                 SELECT arrayJoin(arrayZip(arrayEnumerate(list), list)) AS found FROM ( \
                     SELECT JSONExtractArrayRaw(trace) AS list FROM {RAW_TRACES_TABLE} \
                     WHERE chain_id = {chain_id} AND block_number = {block} LIMIT 1 \
                 ) \
             ) \
         ) WHERE (hash != '' AND hash IN ({})) OR (hash = '' AND place IN ({})) \
         ORDER BY place",
        keys.join(","),
        positions.join(",")
    )
}

fn timestamp_of(header: &Value) -> u64 {
    let evm = header
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(|text| u64::from_str_radix(text.trim_start_matches("0x"), 16).ok());
    evm.or_else(|| {
        header
            .pointer("/block_header/raw_data/timestamp")
            .and_then(Value::as_u64)
            .map(|millis| millis / 1000)
    })
    .unwrap_or_default()
}

fn own_trace(block: Value, key: &str, index: u32) -> Value {
    let Value::Array(mut traces) = block else {
        return Value::Null;
    };
    let hash_of = |trace: &Value| trace.get("txHash").and_then(Value::as_str).map(tx_key);
    if traces.iter().any(|trace| hash_of(trace).is_some()) {
        traces.retain(|trace| hash_of(trace).as_deref() == Some(key));
        return match traces.len() {
            0 => Value::Null,
            1 => traces.remove(0),
            _ => Value::Array(traces),
        };
    }
    match usize::try_from(index) {
        Ok(position) if position < traces.len() => traces.swap_remove(position),
        _ => Value::Null,
    }
}

impl ClickhouseTxRepository {
    pub async fn save_raw(&self, blocks: &[RawBlock]) -> io::Result<()> {
        for chunk in blocks.chunks(BLOCKS_PER_INSERT) {
            self.save_raw_chunk(chunk).await?;
        }
        Ok(())
    }

    async fn save_raw_chunk(&self, blocks: &[RawBlock]) -> io::Result<()> {
        let txs: Vec<RawTxRow<'_>> = blocks
            .iter()
            .flat_map(|block| {
                block.txs.iter().map(|tx| RawTxRow {
                    block_number: block.number,
                    tx_index: tx.index,
                    tx_hash: &tx.tx_hash,
                    tx: tx.tx.to_string(),
                    receipt: tx.receipt.to_string(),
                })
            })
            .collect();
        self.insert_chain_rows(RAW_TXS_TABLE, &txs).await?;
        let headers: Vec<HeaderRow> = blocks
            .iter()
            .map(|block| HeaderRow {
                block_number: block.number,
                header: block.header.to_string(),
            })
            .collect();
        self.insert_chain_rows(RAW_BLOCKS_TABLE, &headers).await
    }

    pub async fn save_raw_traces(&self, traces: &[(u64, Value)]) -> io::Result<()> {
        let rows: Vec<TraceRow> = traces
            .iter()
            .map(|(block_number, trace)| TraceRow {
                block_number: *block_number,
                trace: trace.to_string(),
            })
            .collect();
        for chunk in rows.chunks(BLOCKS_PER_INSERT) {
            self.insert_chain_rows(RAW_TRACES_TABLE, chunk).await?;
        }
        Ok(())
    }

    async fn numbers(&self, table: &str, from: u64, to: u64) -> io::Result<HashSet<u64>> {
        let rows: Vec<NumberRow> = self
            .rows(&format!(
                "SELECT DISTINCT block_number FROM {table} \
                 WHERE chain_id = {} AND block_number BETWEEN {from} AND {to}",
                self.chain_id
            ))
            .await?;
        Ok(rows.into_iter().map(|row| row.block_number).collect())
    }

    pub async fn raw_saved(&self, from: u64, to: u64) -> io::Result<HashSet<u64>> {
        self.numbers(RAW_BLOCKS_TABLE, from, to).await
    }

    pub async fn raw_traced(&self, from: u64, to: u64) -> io::Result<HashSet<u64>> {
        self.numbers(RAW_TRACES_TABLE, from, to).await
    }

    async fn text_of(&self, table: &str, column: &str, block: u64) -> io::Result<Value> {
        let rows: Vec<TextRow> = self
            .rows(&format!(
                "SELECT {column} AS text FROM {table} \
                 WHERE chain_id = {} AND block_number = {block} LIMIT 1",
                self.chain_id
            ))
            .await?;
        Ok(rows
            .into_iter()
            .next()
            .map_or(Value::Null, |row| lenient(row.text)))
    }

    pub async fn raw_trace(&self, block: u64) -> io::Result<Value> {
        self.text_of(RAW_TRACES_TABLE, "trace", block).await
    }

    pub async fn save_node_data(&self, data: &NodeData) -> io::Result<()> {
        let row = NodeDataRow {
            node: data.node.clone(),
            checked_at: data.checked_at,
            head: data.head,
            known: data.known,
            served: data.served,
            earliest: data.earliest.clone(),
        };
        self.insert_chain_rows(NODE_DATA_TABLE, &[row]).await
    }

    pub async fn node_data(&self) -> io::Result<Vec<NodeData>> {
        let rows: Vec<NodeDataRow> = self
            .rows(&format!(
                "SELECT node, checked_at, head, known, served, earliest FROM {NODE_DATA_TABLE} FINAL \
                 WHERE chain_id = {} ORDER BY node",
                self.chain_id
            ))
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| NodeData {
                node: row.node,
                checked_at: row.checked_at,
                head: row.head,
                known: row.known,
                served: row.served,
                earliest: row.earliest,
            })
            .collect())
    }

    async fn islands(&self, table: &str) -> io::Result<Vec<(u64, u64)>> {
        let rows: Vec<IslandRow> = self
            .rows(&format!(
                "SELECT min(block_number) AS from_block, max(block_number) AS to_block FROM ( \
                     SELECT block_number, block_number - row_number() OVER (ORDER BY block_number) AS island \
                     FROM (SELECT DISTINCT block_number FROM {table} WHERE chain_id = {}) \
                 ) GROUP BY island ORDER BY from_block DESC LIMIT {MAX_RANGES}",
                self.chain_id
            ))
            .await?;
        Ok(rows
            .into_iter()
            .rev()
            .map(|row| (row.from_block, row.to_block))
            .collect())
    }

    pub async fn coverage_ranges(&self) -> io::Result<StoredRanges> {
        Ok(StoredRanges {
            indexed: self.islands(BLOCKS_TABLE).await?,
            raw: self.islands(RAW_BLOCKS_TABLE).await?,
            traces: self.islands(RAW_TRACES_TABLE).await?,
        })
    }

    pub async fn raw_stored(&self, hashes: &[String]) -> io::Result<HashSet<String>> {
        let listed = listed_hashes(hashes);
        if listed.is_empty() {
            return Ok(HashSet::new());
        }
        let rows: Vec<TextRow> = self
            .rows(&format!(
                "SELECT DISTINCT tx_hash AS text FROM {RAW_TXS_TABLE} \
                 WHERE chain_id = {} AND tx_hash IN ({})",
                self.chain_id,
                listed.join(",")
            ))
            .await?;
        Ok(rows.into_iter().map(|row| row.text).collect())
    }

    pub fn chain_id(&self) -> u64 {
        self.chain_id
    }

    fn wanted(&self, filter: &RawFilter) -> Option<Wanted> {
        let mut conditions = vec![format!("chain_id = {}", self.chain_id)];
        if let Some(from) = filter.from_block {
            conditions.push(format!("block_number >= {from}"));
        }
        if let Some(to) = filter.to_block {
            conditions.push(format!("block_number <= {to}"));
        }
        let blocks = conditions.join(" AND ");
        if let Some(address) = &filter.address {
            conditions.push(party_condition(address)?);
        }
        if let Some(hashes) = &filter.hashes {
            let listed = listed_hashes(hashes);
            if listed.is_empty() {
                return None;
            }
            conditions.push(format!("tx_hash IN ({})", listed.join(",")));
        }
        Some(Wanted {
            blocks,
            txs: conditions.join(" AND "),
        })
    }

    pub async fn raw_totals(&self, filter: &RawFilter) -> io::Result<(u64, u64)> {
        let Some(Wanted { blocks, txs }) = self.wanted(filter) else {
            return Ok((0, 0));
        };
        let txs: Vec<TotalRow> = self
            .rows(&format!(
                "SELECT count() AS value FROM {RAW_TXS_TABLE} FINAL WHERE {txs}"
            ))
            .await?;
        let blocks: Vec<TotalRow> = self
            .rows(&format!(
                "SELECT uniqExact(block_number) AS value FROM {RAW_BLOCKS_TABLE} WHERE {blocks}"
            ))
            .await?;
        Ok((
            txs.first().map_or(0, |row| row.value),
            blocks.first().map_or(0, |row| row.value),
        ))
    }

    pub async fn raw_rows(&self, filter: &RawFilter) -> io::Result<Vec<RawRow>> {
        let Some(Wanted { txs, .. }) = self.wanted(filter) else {
            return Ok(Vec::new());
        };
        let rows: Vec<PageRow> = self
            .rows(&format!(
                "SELECT block_number, tx_index, tx_hash, tx, receipt FROM {RAW_TXS_TABLE} FINAL \
                 WHERE {txs} ORDER BY block_number DESC, tx_index DESC LIMIT {} OFFSET {}",
                filter.limit, filter.offset
            ))
            .await?;

        let numbers: HashSet<u64> = rows.iter().map(|row| row.block_number).collect();
        let headers: Vec<HeaderText> = if numbers.is_empty() {
            Vec::new()
        } else {
            let listed: Vec<String> = numbers.iter().map(u64::to_string).collect();
            self.rows(&format!(
                "SELECT block_number, header FROM {RAW_BLOCKS_TABLE} \
                 WHERE chain_id = {} AND block_number IN ({})",
                self.chain_id,
                listed.join(",")
            ))
            .await?
        };
        let timestamps: HashMap<u64, u64> = headers
            .into_iter()
            .map(|row| (row.block_number, timestamp_of(&lenient(row.header))))
            .collect();

        Ok(rows
            .into_iter()
            .map(|row| RawRow {
                block_number: row.block_number,
                tx_index: row.tx_index,
                timestamp: timestamps
                    .get(&row.block_number)
                    .copied()
                    .unwrap_or_default(),
                tx: lenient(row.tx),
                receipt: lenient(row.receipt),
                tx_hash: row.tx_hash,
            })
            .collect())
    }

    pub async fn raw_page(&self, filter: &RawFilter) -> io::Result<RawPage> {
        let (total, stored_blocks) = self.raw_totals(filter).await?;
        Ok(RawPage {
            total,
            stored_blocks,
            rows: self.raw_rows(filter).await?,
        })
    }

    pub async fn raw_traces_of(&self, rows: &[RawRow]) -> io::Result<HashMap<String, Value>> {
        let mut wanted: BTreeMap<u64, Vec<(&str, u32)>> = BTreeMap::new();
        for row in rows {
            wanted
                .entry(row.block_number)
                .or_default()
                .push((&row.tx_hash, row.tx_index));
        }
        if wanted.is_empty() {
            return Ok(HashMap::new());
        }
        let listed: Vec<String> = wanted.keys().map(u64::to_string).collect();
        let traced: Vec<NumberRow> = self
            .rows(&format!(
                "SELECT DISTINCT block_number FROM {RAW_TRACES_TABLE} \
                 WHERE chain_id = {} AND block_number IN ({})",
                self.chain_id,
                listed.join(",")
            ))
            .await?;
        let asked = traced.into_iter().filter_map(|row| {
            let txs = wanted.get(&row.block_number)?;
            Some(self.block_traces(row.block_number, txs))
        });
        let found: Vec<Vec<(String, Value)>> = futures::stream::iter(asked)
            .buffer_unordered(TRACED_BLOCKS_IN_FLIGHT)
            .try_collect()
            .await?;
        Ok(found.into_iter().flatten().collect())
    }

    async fn block_traces(
        &self,
        block: u64,
        txs: &[(&str, u32)],
    ) -> io::Result<Vec<(String, Value)>> {
        let rows: Vec<TraceText> = self.rows(&trace_query(self.chain_id, block, txs)).await?;
        let mut named: HashMap<String, Vec<Value>> = HashMap::new();
        let mut placed: HashMap<u64, Value> = HashMap::new();
        for row in rows {
            let trace = lenient(row.text);
            if row.hash.is_empty() {
                placed.insert(row.place, trace);
            } else {
                named.entry(row.hash).or_default().push(trace);
            }
        }
        Ok(txs
            .iter()
            .filter_map(|(key, index)| {
                let trace = match named.remove(*key) {
                    Some(mut own) if own.len() == 1 => own.remove(0),
                    Some(own) => Value::Array(own),
                    None => placed.remove(&(u64::from(*index) + 1))?,
                };
                Some(((*key).to_owned(), trace))
            })
            .collect())
    }

    pub async fn raw_transaction(&self, key: &str) -> io::Result<Option<RawTransaction>> {
        if key.len() != 64 || !key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Ok(None);
        }
        let rows: Vec<FoundRow> = self
            .rows(&format!(
                "SELECT block_number, tx_index, tx, receipt FROM {RAW_TXS_TABLE} \
                 WHERE chain_id = {} AND tx_hash = '{key}' LIMIT 1",
                self.chain_id
            ))
            .await?;
        let Some(row) = rows.into_iter().next() else {
            return Ok(None);
        };
        let header = self
            .text_of(RAW_BLOCKS_TABLE, "header", row.block_number)
            .await?;
        Ok(Some(RawTransaction {
            block_number: row.block_number,
            tx_index: row.tx_index,
            timestamp: timestamp_of(&header),
            header,
            tx: lenient(row.tx),
            receipt: lenient(row.receipt),
            trace: own_trace(
                self.raw_trace(row.block_number).await?,
                key,
                row.tx_index,
            ),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_hex_addresses_reach_the_query() {
        assert!(party_condition(&format!("0x{}", "ab".repeat(20))).is_some());
        assert!(party_condition(&format!("41{}", "ab".repeat(20))).is_some());
        assert!(party_condition("' OR 1 = 1 --").is_none());
        assert!(party_condition("0xabc").is_none());
    }

    #[test]
    fn traces_are_asked_only_for_the_wanted_transactions() {
        let key = "ab".repeat(32);
        let query = trace_query(1, 7, &[(&key, 0), ("' OR 1 = 1 --", 4)]);
        assert!(query.contains(&format!("hash IN ('{key}')")));
        assert!(query.contains("place IN (1,5)"));
        assert!(!query.contains("OR 1 = 1"));
    }

    #[test]
    fn a_broken_row_is_kept_as_text() {
        assert_eq!(lenient("{\"a\"".to_owned()), "{\"a\"");
        assert_eq!(lenient("null".to_owned()), Value::Null);
    }

    #[test]
    fn the_timestamp_is_read_from_both_header_shapes() {
        assert_eq!(
            timestamp_of(&serde_json::json!({ "timestamp": "0x10" })),
            16
        );
        let tron = serde_json::json!({ "block_header": { "raw_data": { "timestamp": 5000 } } });
        assert_eq!(timestamp_of(&tron), 5);
    }
}

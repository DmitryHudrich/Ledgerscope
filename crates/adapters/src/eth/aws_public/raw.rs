use std::{
    collections::{BTreeMap, HashMap},
    io,
};

use arrow_array::{
    Array, BooleanArray, Float64Array, Int64Array, ListArray, RecordBatch, StringArray,
    TimestampNanosecondArray,
};
use domain::eth::BlockRange;
use serde_json::{Map, Value, json};

use super::{AwsPublicTxSource, LOGS, TRANSACTIONS, read, wei};
use crate::eth::raw::{RawBlock, RawSource, RawTx, tx_key};

pub(super) const BLOCKS: &str = "blocks";
pub(super) const TRACES: &str = "traces";

const DATASET_WINDOW: u64 = 1_000;
const EXACT_DOUBLE: f64 = 9_007_199_254_740_992.0;
const SKIPPED: [&str; 3] = ["date", "last_modified", "block_timestamp"];
const MISSING: [&str; 3] = ["", "None", "null"];
const QUANTITIES: [&str; 16] = [
    "gas",
    "nonce",
    "blockNumber",
    "transactionIndex",
    "gasPrice",
    "cumulativeGasUsed",
    "gasUsed",
    "effectiveGasPrice",
    "status",
    "type",
    "maxFeePerGas",
    "maxPriorityFeePerGas",
    "number",
    "size",
    "baseFeePerGas",
    "gasLimit",
];

fn camel(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut upper = false;
    for letter in name.chars() {
        if letter == '_' {
            upper = true;
        } else if upper {
            out.extend(letter.to_uppercase());
            upper = false;
        } else {
            out.push(letter);
        }
    }
    out
}

fn renamed(column: &str) -> String {
    match column {
        "from_address" => "from".to_owned(),
        "to_address" => "to".to_owned(),
        "transaction_type" | "trace_type" => "type".to_owned(),
        "transaction_hash" => "txHash".to_owned(),
        "receipt_gas_used" => "gasUsed".to_owned(),
        "receipt_status" => "status".to_owned(),
        "receipt_cumulative_gas_used" => "cumulativeGasUsed".to_owned(),
        "receipt_effective_gas_price" => "effectiveGasPrice".to_owned(),
        "receipt_contract_address" => "contractAddress".to_owned(),
        other => camel(other),
    }
}

fn hex(value: u128) -> Value {
    Value::String(format!("0x{value:x}"))
}

fn double(name: &str, value: f64) -> Value {
    if !value.is_finite() || value < 0.0 {
        return Value::Null;
    }
    match name {
        "value" => Value::String(format!("0x{:x}", wei(value))),
        "gas" | "gasUsed" => hex(value as u128),
        _ => Value::String(format!("{value:.0}")),
    }
}

fn cell(column: &dyn Array, name: &str, row: usize) -> Value {
    if column.is_null(row) {
        return Value::Null;
    }
    let any = column.as_any();
    if let Some(array) = any.downcast_ref::<StringArray>() {
        let text = array.value(row);
        return if MISSING.contains(&text) {
            Value::Null
        } else {
            Value::String(text.to_owned())
        };
    }
    if let Some(array) = any.downcast_ref::<Int64Array>() {
        let value = array.value(row);
        return match u128::try_from(value) {
            Ok(value) if QUANTITIES.contains(&name) => hex(value),
            _ => json!(value),
        };
    }
    if let Some(array) = any.downcast_ref::<Float64Array>() {
        return double(name, array.value(row));
    }
    if let Some(array) = any.downcast_ref::<BooleanArray>() {
        return Value::Bool(array.value(row));
    }
    if let Some(array) = any.downcast_ref::<TimestampNanosecondArray>() {
        return hex(u128::try_from(array.value(row) / 1_000_000_000).unwrap_or_default());
    }
    if let Some(array) = any.downcast_ref::<ListArray>() {
        let items = array.value(row);
        return Value::Array(
            (0..items.len())
                .map(|index| cell(items.as_ref(), name, index))
                .collect(),
        );
    }
    Value::Null
}

fn rows(batch: &RecordBatch) -> Vec<Map<String, Value>> {
    let columns: Vec<(String, usize)> = batch
        .schema()
        .fields()
        .iter()
        .enumerate()
        .filter(|(_, field)| !SKIPPED.contains(&field.name().as_str()))
        .map(|(index, field)| (renamed(field.name()), index))
        .collect();
    (0..batch.num_rows())
        .map(|row| {
            columns
                .iter()
                .map(|(name, index)| {
                    let value = cell(batch.column(*index).as_ref(), name, row);
                    (name.clone(), value)
                })
                .collect()
        })
        .collect()
}

fn number_of(row: &Map<String, Value>, key: &str) -> Option<u64> {
    match row.get(key)? {
        Value::String(text) => u64::from_str_radix(text.strip_prefix("0x")?, 16).ok(),
        value => value.as_u64(),
    }
}

fn rounded_values(batch: &RecordBatch) -> Vec<bool> {
    let values = batch
        .column_by_name("value")
        .and_then(|column| column.as_any().downcast_ref::<Float64Array>());
    (0..batch.num_rows())
        .map(|row| {
            values.is_some_and(|values| !values.is_null(row) && values.value(row) > EXACT_DOUBLE)
        })
        .collect()
}

const RECEIPT_FIELDS: [&str; 5] = [
    "gasUsed",
    "status",
    "cumulativeGasUsed",
    "effectiveGasPrice",
    "contractAddress",
];

fn split_tx(mut row: Map<String, Value>, rounded: bool) -> Option<(u64, RawTx)> {
    let block = number_of(&row, "blockNumber")?;
    let index = u32::try_from(number_of(&row, "transactionIndex")?).ok()?;
    let tx_hash = tx_key(row.get("hash")?.as_str()?);
    let mut receipt: Map<String, Value> = RECEIPT_FIELDS
        .iter()
        .filter_map(|field| Some(((*field).to_owned(), row.remove(*field)?)))
        .collect();
    if let Some(hash) = row.get("hash") {
        receipt.insert("transactionHash".to_owned(), hash.clone());
    }
    if rounded {
        row.insert("valueRounded".to_owned(), Value::Bool(true));
    }
    Some((
        block,
        RawTx {
            tx_hash,
            index,
            tx: Value::Object(row),
            receipt: Value::Object(receipt),
        },
    ))
}

impl AwsPublicTxSource {
    async fn table_rows(
        &self,
        table: &str,
        date: &str,
        column: &str,
        span: BlockRange,
    ) -> io::Result<Vec<RecordBatch>> {
        let mut batches = Vec::new();
        for path in self.local(table, date).await? {
            batches.extend(read(&path, None, column, span).await?);
        }
        Ok(batches)
    }

    pub(super) async fn day_raw(&self, date: &str, span: BlockRange) -> io::Result<Vec<RawBlock>> {
        let mut blocks: BTreeMap<u64, RawBlock> = BTreeMap::new();
        for batch in self.table_rows(BLOCKS, date, "number", span).await? {
            let stamps = batch
                .column_by_name("timestamp")
                .and_then(|column| column.as_any().downcast_ref::<TimestampNanosecondArray>());
            for (row, mut header) in rows(&batch).into_iter().enumerate() {
                let Some(number) = number_of(&header, "number") else {
                    continue;
                };
                if let Some(stamps) = stamps {
                    header.insert("timestamp".to_owned(), cell(stamps, "timestamp", row));
                }
                header.insert("source".to_owned(), json!("aws-public"));
                blocks.insert(
                    number,
                    RawBlock {
                        number,
                        header: Value::Object(header),
                        txs: Vec::new(),
                    },
                );
            }
        }

        let mut logs: HashMap<String, Vec<Value>> = HashMap::new();
        for batch in self.table_rows(LOGS, date, "block_number", span).await? {
            for log in rows(&batch) {
                if let Some(hash) = log.get("txHash").and_then(Value::as_str) {
                    logs.entry(tx_key(hash))
                        .or_default()
                        .push(Value::Object(log));
                }
            }
        }

        for batch in self
            .table_rows(TRANSACTIONS, date, "block_number", span)
            .await?
        {
            let rounded = rounded_values(&batch);
            for (row, rounded) in rows(&batch).into_iter().zip(rounded) {
                let Some((block, mut tx)) = split_tx(row, rounded) else {
                    continue;
                };
                if let Some(receipt) = tx.receipt.as_object_mut() {
                    let own = logs.remove(&tx.tx_hash).unwrap_or_default();
                    receipt.insert("logs".to_owned(), Value::Array(own));
                }
                if let Some(found) = blocks.get_mut(&block) {
                    found.txs.push(tx);
                }
            }
        }

        let mut blocks: Vec<RawBlock> = blocks.into_values().collect();
        for block in &mut blocks {
            block.txs.sort_by_key(|tx| tx.index);
        }
        Ok(blocks)
    }

    pub(super) async fn day_traces(
        &self,
        date: &str,
        span: BlockRange,
    ) -> io::Result<Vec<(u64, Value)>> {
        let mut blocks: BTreeMap<u64, Vec<Value>> = BTreeMap::new();
        for batch in self.table_rows(TRACES, date, "block_number", span).await? {
            for trace in rows(&batch) {
                if let Some(block) = number_of(&trace, "blockNumber") {
                    blocks.entry(block).or_default().push(Value::Object(trace));
                }
            }
        }
        Ok(blocks
            .into_iter()
            .map(|(block, traces)| (block, Value::Array(traces)))
            .collect())
    }

    pub(super) async fn keep_raw(&self, date: &str, span: BlockRange) -> io::Result<()> {
        let Some(archive) = &self.archive else {
            return Ok(());
        };
        let (from, to) = (span.from_block(), span.to_block());
        let saved = archive.raw_saved(from, to).await?;
        let mut blocks = self.day_raw(date, span).await?;
        blocks.retain(|block| !saved.contains(&block.number));
        archive.save_raw(&blocks).await?;

        if self.config.traces {
            let traced = archive.raw_traced(from, to).await?;
            let mut traces = self.day_traces(date, span).await?;
            traces.retain(|(block, _)| !traced.contains(block));
            archive.save_raw_traces(&traces).await?;
        }
        Ok(())
    }
}

#[async_trait::async_trait]
impl RawSource for AwsPublicTxSource {
    async fn raw_blocks(&self, from: u64, to: u64) -> io::Result<Vec<RawBlock>> {
        let span = BlockRange::new(from, to);
        let mut blocks = Vec::new();
        for (date, _) in self.days_for(span).await? {
            blocks.extend(self.day_raw(&date, span).await?);
        }
        let expected = to.saturating_sub(from).saturating_add(1);
        if (blocks.len() as u64) < expected {
            return Err(io::Error::other(format!(
                "the aws public dataset does not hold all of blocks {from}..={to}"
            )));
        }
        Ok(blocks)
    }

    fn window(&self) -> u64 {
        DATASET_WINDOW
    }

    fn traces_apart(&self) -> bool {
        true
    }

    async fn traces(&self, from: u64, to: u64) -> io::Result<Vec<(u64, Value)>> {
        let span = BlockRange::new(from, to);
        let mut traces = Vec::new();
        for (date, _) in self.days_for(span).await? {
            traces.extend(self.day_traces(&date, span).await?);
        }
        Ok(traces)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use arrow_array::ArrayRef;

    use super::*;

    #[test]
    fn a_dataset_row_reads_like_a_node_answer() {
        let batch = RecordBatch::try_from_iter([
            (
                "hash",
                Arc::new(StringArray::from(vec!["0xAB"])) as ArrayRef,
            ),
            ("block_number", Arc::new(Int64Array::from(vec![10]))),
            ("transaction_index", Arc::new(Int64Array::from(vec![2]))),
            ("from_address", Arc::new(StringArray::from(vec!["0x1"]))),
            ("value", Arc::new(Float64Array::from(vec![3e18]))),
            ("receipt_gas_used", Arc::new(Int64Array::from(vec![21_000]))),
        ])
        .unwrap();

        assert_eq!(rounded_values(&batch), [true]);
        let row = rows(&batch).remove(0);
        let (block, tx) = split_tx(row, true).unwrap();

        assert_eq!((block, tx.index, tx.tx_hash.as_str()), (10, 2, "ab"));
        assert_eq!(tx.tx["from"], "0x1");
        assert_eq!(tx.tx["value"], "0x29a2241af62c0000");
        assert_eq!(tx.tx["valueRounded"], true);
        assert_eq!(tx.receipt["gasUsed"], "0x5208");
    }

    #[test]
    fn dataset_traces_are_read_as_inner_transfers() {
        let hash = format!("0x{}", "ab".repeat(32));
        let (a, b) = (
            format!("0x{}", "11".repeat(20)),
            format!("0x{}", "22".repeat(20)),
        );
        let text = |values: [&str; 3]| Arc::new(StringArray::from(values.to_vec())) as ArrayRef;
        let whole = |values: [i64; 3]| Arc::new(Int64Array::from(values.to_vec())) as ArrayRef;
        let batch = RecordBatch::try_from_iter([
            ("transaction_hash", text([&hash; 3])),
            ("from_address", text([&a, &b, &b])),
            ("to_address", text([&b, &a, &a])),
            (
                "value",
                Arc::new(Float64Array::from(vec![9e18, 5.0, 7.0])) as ArrayRef,
            ),
            ("trace_type", text(["call"; 3])),
            ("call_type", text(["call"; 3])),
            ("trace_address", text(["", "0", "1"])),
            ("subtraces", whole([2, 0, 0])),
            ("error", text(["", "", "Reverted"])),
            ("status", whole([1, 1, 0])),
        ])
        .unwrap();
        let traces: Vec<Value> = rows(&batch).into_iter().map(Value::Object).collect();

        let found = crate::eth::traces::moves_of_block(&traces);
        assert_eq!(found.len(), 1);
        assert!(found[0].exact);
        assert_eq!(found[0].moves.len(), 1);
        assert_eq!(found[0].moves[0].amount.to::<u64>(), 5);
    }
}

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io,
};

use alloy_primitives::{TxHash, U256};
use application::eth::ports::{FoundMoves, NativeMoveSource};
use domain::eth::{EthAddress, NativeMove, SourceKind, TagSource};
use serde_json::{Map, Value};

use crate::eth::ClickhouseTxRepository;

const SOURCE: &str = "aws_public.traces";
const EXACT_DOUBLE_WEI: u64 = 1 << 53;
const BORROWED_CALLS: [&str; 3] = ["delegatecall", "callcode", "staticcall"];

type Row = Map<String, Value>;
type Path = Vec<u32>;

pub struct StoredTraces {
    store: ClickhouseTxRepository,
}

impl StoredTraces {
    pub fn new(store: ClickhouseTxRepository) -> Self {
        Self { store }
    }
}

#[async_trait::async_trait]
impl NativeMoveSource for StoredTraces {
    fn source(&self) -> TagSource {
        TagSource::new(SourceKind::Provider, SOURCE, 1)
    }

    fn by_block(&self) -> bool {
        true
    }

    async fn moves(&self, _tx: &TxHash, block: u64) -> io::Result<Option<Vec<FoundMoves>>> {
        let traces = self.store.raw_trace(block).await?;
        Ok(traces.as_array().map(|rows| moves_of_block(rows)))
    }
}

pub(crate) fn moves_of_block(rows: &[Value]) -> Vec<FoundMoves> {
    let mut by_tx: HashMap<TxHash, Vec<&Row>> = HashMap::new();
    for row in rows.iter().filter_map(Value::as_object) {
        let tx = row
            .get("txHash")
            .and_then(Value::as_str)
            .and_then(|raw| raw.parse().ok());
        if let Some(tx) = tx {
            by_tx.entry(tx).or_default().push(row);
        }
    }
    by_tx
        .into_iter()
        .filter_map(|(tx, rows)| {
            let moves = moves_of_tx(&rows)?;
            let exact = moves
                .iter()
                .all(|step| step.amount <= U256::from(EXACT_DOUBLE_WEI));
            Some(FoundMoves { tx, moves, exact })
        })
        .collect()
}

fn moves_of_tx(rows: &[&Row]) -> Option<Vec<NativeMove>> {
    let mut calls: BTreeMap<Path, &Row> = BTreeMap::new();
    for row in rows {
        if calls.insert(path_of(row)?, row).is_some() {
            return None;
        }
    }
    if !whole(&calls) {
        return None;
    }

    let mut undone: HashSet<&[u32]> = HashSet::new();
    let mut moves = Vec::new();
    for (path, call) in &calls {
        let parent = path.split_last().map(|(_, parent)| parent);
        if failed(call) || parent.is_some_and(|parent| undone.contains(parent)) {
            undone.insert(path);
            continue;
        }
        if parent.is_some()
            && let Some(step) = step_of(call)?
        {
            moves.push(step);
        }
    }
    Some(moves)
}

fn whole(calls: &BTreeMap<Path, &Row>) -> bool {
    let mut children: HashMap<&[u32], u64> = HashMap::new();
    for path in calls.keys() {
        if let Some((_, parent)) = path.split_last() {
            *children.entry(parent).or_default() += 1;
        }
    }
    calls.contains_key(&Path::new())
        && children.keys().all(|parent| calls.contains_key(*parent))
        && calls.iter().all(|(path, call)| {
            let told = call.get("subtraces").and_then(Value::as_u64);
            let found = children.get(path.as_slice()).copied().unwrap_or_default();
            told.is_none_or(|told| told == found)
        })
}

fn path_of(row: &Row) -> Option<Path> {
    match row.get("traceAddress")? {
        Value::Null => Some(Path::new()),
        Value::String(raw) => raw
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .split(',')
            .map(str::trim)
            .filter(|step| !step.is_empty())
            .map(|step| step.parse().ok())
            .collect(),
        Value::Array(steps) => steps
            .iter()
            .map(|step| match step {
                Value::String(raw) => raw.trim().parse().ok(),
                step => step.as_u64().and_then(|step| step.try_into().ok()),
            })
            .collect(),
        _ => None,
    }
}

fn failed(call: &Row) -> bool {
    let error = call.get("error").is_some_and(|error| !error.is_null());
    let status = call.get("status").and_then(Value::as_str);
    error || status == Some("0x0")
}

fn step_of(call: &Row) -> Option<Option<NativeMove>> {
    let text = |field: &str| call.get(field).and_then(Value::as_str);
    match text("type")? {
        "call" => match text("callType")? {
            "call" => {}
            borrowed if BORROWED_CALLS.contains(&borrowed) => return Some(None),
            _ => return None,
        },
        "create" | "suicide" => {}
        _ => return None,
    }
    let amount: U256 = text("value")?.parse().ok()?;
    if amount.is_zero() {
        return Some(None);
    }
    let address = |field: &str| text(field)?.parse::<EthAddress>().ok();
    Some(Some(NativeMove {
        from: address("from")?,
        to: address("to")?,
        amount,
    }))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const EXACT: u64 = EXACT_DOUBLE_WEI;

    fn account(byte: u8) -> String {
        format!("0x{}", hex::encode([byte; 20]))
    }

    fn call(path: &str, value: u64) -> Value {
        let path = if path.is_empty() {
            Value::Null
        } else {
            json!(path)
        };
        json!({
            "txHash": TxHash::with_last_byte(1).to_string(),
            "from": account(1),
            "to": account(2),
            "value": format!("0x{value:x}"),
            "type": "call",
            "callType": "call",
            "traceAddress": path,
            "error": null,
            "status": "0x1"
        })
    }

    fn with(mut row: Value, field: &str, value: Value) -> Value {
        row[field] = value;
        row
    }

    fn amounts(rows: &[Value]) -> Option<(Vec<u64>, bool)> {
        moves_of_block(rows).pop().map(|found| {
            let amounts = found.moves.iter().map(|step| step.amount.to()).collect();
            (amounts, found.exact)
        })
    }

    #[test]
    fn only_calls_that_moved_the_coin_are_taken_in_their_order() {
        let rows = [
            call("10", 8),
            call("", 100),
            call("0", 1),
            with(call("1", 2), "callType", json!("delegatecall")),
            call("1,0", 3),
            with(call("2", 4), "callType", json!("callcode")),
            with(call("3", 5), "callType", json!("staticcall")),
            with(call("4", 6), "type", json!("create")),
            with(call("5", 7), "type", json!("suicide")),
            call("6", 0),
            call("7", 0),
            call("8", 0),
            call("9", 0),
        ];
        assert_eq!(amounts(&rows), Some((vec![1, 3, 6, 7, 8], true)));
    }

    #[test]
    fn everything_inside_a_reverted_call_is_undone() {
        let rows = [
            call("", 0),
            with(call("0", 1), "error", json!("Reverted")),
            call("0,0", 2),
            call("0,0,0", 3),
            with(call("1", 4), "status", json!("0x0")),
            call("1,0", 5),
            call("2", 6),
        ];
        assert_eq!(amounts(&rows), Some((vec![6], true)));

        let undone = [with(call("", 9), "error", json!("Reverted")), call("0", 1)];
        assert_eq!(amounts(&undone), Some((vec![], true)));
    }

    #[test]
    fn an_amount_a_double_may_have_rounded_is_not_exact() {
        assert_eq!(
            amounts(&[call("", EXACT + 2), call("0", EXACT)]),
            Some((vec![EXACT], true))
        );
        assert_eq!(
            amounts(&[call("", 0), call("0", 1), call("1", EXACT + 2)]),
            Some((vec![1, EXACT + 2], false))
        );
        let undone = with(call("0", EXACT + 2), "error", json!("Reverted"));
        assert_eq!(amounts(&[call("", 0), undone]), Some((vec![], true)));
    }

    #[test]
    fn an_incomplete_or_unreadable_tree_claims_nothing() {
        let broken = [
            vec![call("0", 1)],
            vec![call("", 0), call("0,0", 1)],
            vec![call("", 0), call("0", 1), call("0", 1)],
            vec![with(call("", 0), "subtraces", json!(2)), call("0", 1)],
            vec![call("", 0), with(call("0", 1), "value", Value::Null)],
            vec![call("", 0), with(call("0", 1), "to", json!("0x12"))],
            vec![call("", 0), with(call("0", 1), "callType", Value::Null)],
            vec![call("", 0), with(call("0", 1), "type", json!("what"))],
            vec![call("", 0), call("zero", 1)],
            vec![json!({ "txHash": TxHash::with_last_byte(1).to_string(), "result": {} })],
            vec![json!({ "result": {} }), json!(7)],
        ];
        for rows in broken {
            assert_eq!(amounts(&rows), None, "{rows:?}");
        }
    }

    #[test]
    fn a_path_is_read_from_text_and_from_a_list() {
        let read = |value: Value| path_of(json!({ "traceAddress": value }).as_object().unwrap());
        assert_eq!(read(Value::Null), Some(vec![]));
        assert_eq!(read(json!("[]")), Some(vec![]));
        assert_eq!(read(json!("[0, 12]")), Some(vec![0, 12]));
        assert_eq!(read(json!([3, "4"])), Some(vec![3, 4]));
        assert_eq!(read(json!("-1")), None);
    }
}

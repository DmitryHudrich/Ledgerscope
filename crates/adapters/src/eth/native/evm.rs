use std::collections::HashSet;

use alloy_primitives::{B256, U256};
use domain::{
    chain::ChainFamily,
    native::{
        EvmDetail, EvmTx, InnerCalls, NativeAmount, NativeDetail, NativeKind, NativeTransaction,
        Origin, Outcome, Puzzle,
    },
};
use serde_json::{Map, Value};

use super::{RawParts, Reader, both, bytes, clean, quantity, revert_text, selector, small};

const BARE_TRANSFER_GAS: u64 = 21_000;
const EXACT_DOUBLE: u64 = 9_007_199_254_740_992;

struct Frame<'a> {
    call: &'a Value,
    kind: String,
    path: String,
    depth: u32,
    undone: bool,
    exact: bool,
}

struct Trace<'a> {
    root: Option<&'a Value>,
    frames: Vec<Frame<'a>>,
}

pub fn read(parts: &RawParts<'_>) -> NativeTransaction {
    let reader = Reader {
        chain: parts.chain,
        family: ChainFamily::Evm,
    };
    let (tx, receipt) = (parts.tx, parts.receipt);
    let trace = trace_of(parts.trace);
    let outcome = match small(&receipt["status"]) {
        Some(1) => Outcome::Applied,
        Some(0) => Outcome::Undone,
        _ => Outcome::Unknown,
    };
    let input = &tx["input"];
    let input_bytes = input
        .as_str()
        .map_or(0, |raw| raw.strip_prefix("0x").unwrap_or(raw).len() / 2)
        as u64;
    let gas_used = small(&receipt["gasUsed"]);
    let summary = EvmTx {
        tx_type: small(&tx["type"]),
        nonce: small(&tx["nonce"]),
        gas_limit: small(&tx["gas"]),
        gas_used,
        gas_price: quantity(&receipt["effectiveGasPrice"]).or_else(|| quantity(&tx["gasPrice"])),
        selector: selector(input),
        input_bytes,
        revert_reason: trace
            .as_ref()
            .and_then(|trace| trace.root)
            .filter(|_| outcome == Outcome::Undone)
            .and_then(reason_of),
    };
    let detail = NativeDetail::Evm(EvmDetail::Transaction(summary));
    let mut found = parts.start(detail.clone());
    found.outcome = outcome;

    if !tx.is_object() {
        found.puzzle(
            Origin::transaction("tx"),
            Puzzle::Malformed("transaction"),
            None,
            tx.to_string(),
        );
    } else {
        own_call(&reader, &mut found, parts, input_bytes, detail);
    }

    match trace {
        Some(trace) => {
            found.inner_calls = InnerCalls::Stored;
            for (index, frame) in (0..).zip(&trace.frames) {
                inner_call(&reader, &mut found, index, frame, outcome);
            }
        }
        None if !parts.trace.is_null() => found.puzzle(
            Origin::transaction("trace"),
            Puzzle::Malformed("trace"),
            None,
            parts.trace.to_string(),
        ),
        None if input_bytes == 0 && gas_used == Some(BARE_TRANSFER_GAS) => {
            found.inner_calls = InnerCalls::NoCode;
        }
        None => {}
    }

    if receipt.is_object() && !receipt["logs"].is_array() {
        found.puzzle(
            Origin::receipt("receipt.logs"),
            Puzzle::Malformed("logs"),
            None,
            receipt["logs"].to_string(),
        );
    } else {
        reader.logs(
            &mut found,
            &receipt["logs"],
            "receipt.logs",
            outcome,
            log_detail,
        );
    }
    if !receipt.is_null() && !receipt.is_object() {
        found.puzzle(
            Origin::receipt("receipt"),
            Puzzle::Malformed("receipt"),
            None,
            receipt.to_string(),
        );
    }
    found
}

fn log_detail(raw: &Value, topic: Option<B256>) -> NativeDetail {
    NativeDetail::Evm(EvmDetail::Log {
        log_index: small(&raw["logIndex"]),
        topic,
    })
}

fn own_call(
    reader: &Reader,
    found: &mut NativeTransaction,
    parts: &RawParts<'_>,
    input_bytes: u64,
    detail: NativeDetail,
) {
    let (tx, receipt) = (parts.tx, parts.receipt);
    let outcome = found.outcome;
    let from = reader.party(&tx["from"]);
    if from.is_none() {
        found.puzzle(
            Origin::transaction("tx.from"),
            Puzzle::Malformed("from"),
            None,
            tx["from"].to_string(),
        );
    }
    let amount = quantity(&tx["value"]);
    if amount.is_none() {
        found.puzzle(
            Origin::transaction("tx.value"),
            Puzzle::Malformed("value"),
            from.clone(),
            tx["value"].to_string(),
        );
    }
    let coins = |amount: U256| NativeAmount {
        exact: tx["valueRounded"] != Value::Bool(true),
        ..reader.coins(amount)
    };
    let moved = amount.filter(|amount| !amount.is_zero()).map(coins);
    let path = if moved.is_some() {
        "tx.value"
    } else {
        "tx.input"
    };

    let (kind, to, amount, path) = if tx["to"].is_null() {
        let created = reader.told_party(
            found,
            &receipt["contractAddress"],
            "contractAddress",
            || Origin::receipt("receipt.contractAddress"),
        );
        if created.is_none() && outcome == Outcome::Applied && receipt["contractAddress"].is_null()
        {
            found.puzzle(
                Origin::receipt("receipt.contractAddress"),
                Puzzle::Malformed("contractAddress"),
                from.clone(),
                Value::Null.to_string(),
            );
        }
        (NativeKind::Creation, created, moved, path)
    } else {
        let to = reader.told_party(found, &tx["to"], "to", || Origin::transaction("tx.to"));
        if input_bytes == 0 {
            (NativeKind::Transfer, to, amount.map(coins), "tx.value")
        } else {
            (NativeKind::Call, to, moved, path)
        }
    };
    found.operation = Some(kind.as_str().to_owned());
    found.link(
        Origin::transaction(path),
        kind,
        (from, to),
        amount,
        outcome,
        detail,
    );
}

fn failed(call: &Value) -> bool {
    !call["error"].is_null()
}

fn reason_of(root: &Value) -> Option<String> {
    root["revertReason"]
        .as_str()
        .map(clean)
        .or_else(|| revert_text(&bytes(&root["output"])?))
        .or_else(|| root["error"].as_str().map(clean))
}

fn trace_of(trace: &Value) -> Option<Trace<'_>> {
    match trace {
        Value::Array(list) => flat(
            list.iter()
                .enumerate()
                .map(|(at, call)| (format!("trace[{at}]"), call))
                .collect(),
        ),
        Value::Object(fields) if fields.contains_key("traceAddress") => {
            flat(vec![("trace".to_owned(), trace)])
        }
        Value::Object(fields) => match fields.get("result") {
            Some(root) => nested(root, "trace.result"),
            None => nested(trace, "trace"),
        },
        _ => None,
    }
}

fn nested<'a>(root: &'a Value, path: &str) -> Option<Trace<'a>> {
    root["type"].as_str()?;
    let mut frames = Vec::new();
    let mut waiting = vec![(root, path.to_owned(), 0u32, false)];
    while let Some((call, path, depth, above)) = waiting.pop() {
        let undone = above || failed(call);
        if let Some(inner) = call["calls"].as_array() {
            waiting.extend(inner.iter().enumerate().rev().map(|(at, call)| {
                (
                    call,
                    format!("{path}.calls[{at}]"),
                    depth.saturating_add(1),
                    undone,
                )
            }));
        }
        if depth > 0 {
            frames.push(Frame {
                call,
                kind: call["type"].as_str().unwrap_or_default().to_uppercase(),
                path,
                depth,
                undone,
                exact: true,
            });
        }
    }
    Some(Trace {
        root: Some(root),
        frames,
    })
}

fn flat(list: Vec<(String, &Value)>) -> Option<Trace<'_>> {
    let mut calls: Vec<(Option<Vec<u64>>, String, &Value)> = list
        .into_iter()
        .map(|(path, call)| (position(&call["traceAddress"]), path, call))
        .collect();
    calls.sort_by(|one, other| one.0.cmp(&other.0));
    let broken: HashSet<Vec<u64>> = calls
        .iter()
        .filter(|(_, _, call)| failed(call))
        .filter_map(|(position, _, _)| position.clone())
        .collect();
    let mut root = None;
    let mut frames = Vec::new();
    for (position, path, call) in calls {
        if root.is_none() && position.as_ref().is_some_and(Vec::is_empty) {
            root = Some(call);
            continue;
        }
        let kind = match call["type"].as_str().unwrap_or_default() {
            "call" => call["callType"].as_str().unwrap_or("call"),
            "suicide" => "selfdestruct",
            kind => kind,
        };
        let above = position.as_ref().is_some_and(|position| {
            (0..position.len()).any(|end| broken.contains(&position[..end]))
        });
        frames.push(Frame {
            call,
            kind: kind.to_uppercase(),
            path,
            depth: position
                .as_ref()
                .and_then(|position| u32::try_from(position.len()).ok())
                .unwrap_or_default(),
            undone: above || failed(call) || small(&call["status"]) == Some(0),
            exact: quantity(&call["value"]).is_none_or(|amount| amount <= U256::from(EXACT_DOUBLE)),
        });
    }
    Some(Trace { root, frames })
}

fn position(value: &Value) -> Option<Vec<u64>> {
    match value {
        Value::Null => Some(Vec::new()),
        Value::Array(steps) => steps.iter().map(small).collect(),
        Value::String(steps) => {
            let steps = steps.trim_matches(['[', ']', ' ']);
            if steps.is_empty() {
                return Some(Vec::new());
            }
            steps
                .split([',', '_'])
                .map(|step| step.trim().parse().ok())
                .collect()
        }
        _ => None,
    }
}

fn alone(call: &Value) -> String {
    match call {
        Value::Object(fields) => {
            let own: Map<String, Value> = fields
                .iter()
                .filter(|(name, _)| *name != "calls")
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
            Value::Object(own).to_string()
        }
        other => other.to_string(),
    }
}

fn inner_call(
    reader: &Reader,
    found: &mut NativeTransaction,
    index: u32,
    frame: &Frame<'_>,
    outcome: Outcome,
) {
    let call = frame.call;
    let origin = || Origin::inner_call(index, frame.path.clone());
    let from = reader.party(&call["from"]);
    let to = reader.party(&call["to"]);
    let bare = matches!(call["input"].as_str(), None | Some("" | "0x"));
    let value = match &call["value"] {
        Value::Null => Some(U256::ZERO),
        value => quantity(value),
    };
    let coins = value
        .filter(|amount| !amount.is_zero())
        .map(|amount| NativeAmount {
            exact: frame.exact,
            ..reader.coins(amount)
        });
    let (kind, amount) = match frame.kind.as_str() {
        "CALL" if bare && coins.is_some() => (NativeKind::Transfer, coins),
        "CALL" => (NativeKind::Call, coins),
        "DELEGATECALL" | "STATICCALL" | "CALLCODE" => (NativeKind::Call, None),
        "CREATE" | "CREATE2" => (NativeKind::Creation, coins),
        "SELFDESTRUCT" => (NativeKind::Transfer, coins),
        _ => {
            found.puzzle(origin(), Puzzle::UnknownCall, from.or(to), alone(call));
            return;
        }
    };
    let unreadable = [
        ("from", from.is_none()),
        (
            "to",
            to.is_none() && (kind != NativeKind::Creation || !call["to"].is_null()),
        ),
        ("value", value.is_none()),
    ];
    for (field, _) in unreadable.into_iter().filter(|(_, broken)| *broken) {
        found.puzzle(
            origin(),
            Puzzle::Malformed(field),
            from.clone().or_else(|| to.clone()),
            alone(call),
        );
    }
    found.link(
        origin(),
        kind,
        (from, to),
        amount,
        both(outcome, frame.undone),
        NativeDetail::Evm(EvmDetail::InnerCall {
            call: frame.kind.clone(),
            depth: frame.depth,
            selector: selector(&call["input"]),
            gas_used: small(&call["gasUsed"]),
            error: call["error"].as_str().map(clean),
        }),
    );
}

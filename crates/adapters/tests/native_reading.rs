use adapters::eth::native::{RawParts, evm, tron};
use alloy_primitives::U256;
use domain::{
    chain::{AssetKind, Bucket, ChainAddress, ETHEREUM, TRON_MAINNET},
    native::{
        EvmDetail, InnerCalls, NativeDetail, NativeKind, NativePlace, NativeTransaction,
        OriginPart, Outcome, Puzzle, TronDetail,
    },
};
use serde_json::{Value, json};

const KEY: &str = "00a18969ed832ade3d9a62cb318ab015af8c5747f138bd8799f48bfb83df4057";
const OWNER: &str = "418f410a6999f56703f9299df5fbb7e43e07c1324e";
const OTHER: &str = "4118184b19c5acd93e4aeb9d287bf1da42aa4d73e9";
const TRANSFER: &str = "0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef";

fn read(
    chain: u64,
    reader: fn(&RawParts<'_>) -> NativeTransaction,
    tx: &Value,
    receipt: &Value,
    trace: &Value,
) -> NativeTransaction {
    reader(&RawParts {
        chain,
        key: KEY,
        place: NativePlace {
            block: 7,
            index: 1,
            timestamp: Some(9),
        },
        tx,
        receipt,
        trace,
    })
}

fn ethereum(tx: &Value, receipt: &Value, trace: &Value) -> NativeTransaction {
    read(ETHEREUM, evm::read, tx, receipt, trace)
}

fn on_tron(tx: &Value, info: &Value) -> NativeTransaction {
    read(TRON_MAINNET, tron::read, tx, info, &Value::Null)
}

fn saved(text: &str) -> (Value, Value) {
    let mut both: Value = serde_json::from_str(text).unwrap();
    (both["tx"].take(), both["receipt"].take())
}

fn shown(bucket: &Option<Bucket>) -> String {
    bucket
        .as_ref()
        .and_then(Bucket::account)
        .map_or_else(|| "-".to_owned(), ChainAddress::to_string)
}

fn account(byte: u8) -> String {
    format!("0x{}", hex::encode([byte; 20]))
}

fn word(byte: u8) -> String {
    format!("0x{}{}", "00".repeat(12), hex::encode([byte; 20]))
}

fn system(kind: &str, value: Value) -> Value {
    json!({
        "txID": KEY,
        "ret": [{ "contractRet": "SUCCESS" }],
        "raw_data": { "contract": [{ "type": kind, "parameter": { "value": value } }] }
    })
}

#[test]
fn a_real_ethereum_deposit_shows_its_call_token_transfer_and_unknown_event() {
    let (tx, receipt) = saved(include_str!("native/evm_token_deposit.json"));
    let found = ethereum(&tx, &receipt, &Value::Null);

    assert_eq!(found.outcome, Outcome::Applied);
    assert_eq!(found.inner_calls, InnerCalls::NotStored);
    let [call, transfer] = found.links() else {
        panic!("{:?}", found.links());
    };
    assert_eq!(call.kind, NativeKind::Call);
    assert_eq!(call.amount, None);
    assert_eq!(call.origin.path, "tx.input");
    assert_eq!(transfer.kind, NativeKind::Transfer);
    assert_eq!(transfer.origin.part, OriginPart::Log);
    assert_eq!(transfer.origin.index, Some(0));
    assert_eq!(transfer.origin.path, "receipt.logs[0]");
    assert_eq!(
        transfer.amount.as_ref().unwrap().amount,
        U256::from(0x1c2a605f4u64)
    );
    assert!(matches!(
        transfer.detail,
        NativeDetail::Evm(EvmDetail::Log {
            log_index: Some(0x45b),
            ..
        })
    ));
    let [event] = found.unrecognized() else {
        panic!("{:?}", found.unrecognized());
    };
    assert_eq!(event.puzzle, Puzzle::UnknownEvent);
    assert_eq!(event.origin.index, Some(1));
    assert_eq!(event.order, 2);
    assert!(event.raw.text.contains("ef519b7eb82aaf6a"));
}

#[test]
fn a_real_tron_payout_shows_its_note_and_token_transfer() {
    let (tx, info) = saved(include_str!("native/tron_token_payout.json"));
    let found = on_tron(&tx, &info);

    assert_eq!(found.operation.as_deref(), Some("TriggerSmartContract"));
    let NativeDetail::Tron(TronDetail::Transaction(detail)) = &found.detail else {
        panic!("{:?}", found.detail);
    };
    assert_eq!(
        detail.note.as_ref().unwrap().text.as_deref(),
        Some("OUT:00A18969ED832ADE3D9A62CB318AB015AF8C5747F138BD8799F48BFB83DF4057")
    );
    assert_eq!(detail.fee, Some(7_843_500));
    let [call, transfer] = found.links() else {
        panic!("{:?}", found.links());
    };
    assert_eq!(shown(&call.to), "TR7NHqjeKQxGTCi8q8ZY4pL8otSzgjLj6t");
    assert_eq!(transfer.origin.path, "receipt.log[0]");
    assert_eq!(
        transfer.amount.as_ref().unwrap().amount,
        U256::from(0x1c038b86bu64)
    );
    assert!(found.unrecognized().is_empty());
}

#[test]
fn real_tron_inner_calls_keep_their_numbers() {
    let info: Value =
        serde_json::from_str(include_str!("native/tron_inner_calls_info.json")).unwrap();
    let tx = system(
        "TriggerSmartContract",
        json!({ "owner_address": OWNER, "contract_address": info["contract_address"], "data": "0a0b0c0d" }),
    );
    let found = on_tron(&tx, &info);

    assert_eq!(found.inner_calls, InnerCalls::Stored);
    let inner: Vec<_> = found
        .links()
        .iter()
        .filter(|link| link.origin.part == OriginPart::InnerCall)
        .collect();
    assert_eq!(inner.len(), 4);
    assert_eq!(inner[3].origin.index, Some(3));
    assert_eq!(inner[3].origin.path, "receipt.internal_transactions[3]");
    assert!(inner.iter().all(|link| link.kind == NativeKind::Call));
    assert_eq!(found.unrecognized().len(), 2);
}

#[test]
fn a_tron_inner_call_moves_coins_and_issued_tokens_unless_it_is_rejected() {
    let tx = system(
        "TriggerSmartContract",
        json!({ "owner_address": OWNER, "contract_address": OTHER, "call_value": 5,
                "token_id": 1002000, "call_token_value": 8 }),
    );
    let call = |rejected: bool| {
        json!({ "caller_address": OTHER, "transferTo_address": OWNER, "note": "63616c6c", "rejected": rejected,
                "callValueInfo": [{ "callValue": 3 }, { "callValue": 4, "tokenId": "1002000" }] })
    };
    let mut broken = call(false);
    broken["callValueInfo"] = json!([{ "callValue": -1 }]);
    broken["transferTo_address"] = json!("ы".repeat(21));
    let info = json!({ "id": KEY, "internal_transactions": [call(false), call(true), broken] });
    let found = on_tron(&tx, &info);

    let told: Vec<_> = found
        .links()
        .iter()
        .map(|link| {
            let amount = link.amount.as_ref();
            (
                link.origin.path.as_str(),
                amount.map(|told| (told.asset.kind.clone(), told.amount.to::<u64>())),
                link.outcome,
            )
        })
        .collect();
    let issued = || AssetKind::Issued("1002000".to_owned());
    assert_eq!(
        told,
        [
            (
                "tx.raw_data.contract[0].parameter.value.call_value",
                Some((AssetKind::Native, 5)),
                Outcome::Applied
            ),
            (
                "tx.raw_data.contract[0].parameter.value.call_token_value",
                Some((issued(), 8)),
                Outcome::Applied
            ),
            (
                "receipt.internal_transactions[0].callValueInfo[0].callValue",
                Some((AssetKind::Native, 3)),
                Outcome::Applied
            ),
            (
                "receipt.internal_transactions[0].callValueInfo[1].callValue",
                Some((issued(), 4)),
                Outcome::Applied
            ),
            (
                "receipt.internal_transactions[1].callValueInfo[0].callValue",
                Some((AssetKind::Native, 3)),
                Outcome::Undone
            ),
            (
                "receipt.internal_transactions[1].callValueInfo[1].callValue",
                Some((issued(), 4)),
                Outcome::Undone
            ),
            ("receipt.internal_transactions[2]", None, Outcome::Applied),
        ]
    );
    let fields: Vec<_> = found
        .unrecognized()
        .iter()
        .map(|item| item.puzzle.field())
        .collect();
    assert_eq!(fields, [Some("transferTo_address"), Some("callValue")]);
}

#[test]
fn a_system_operation_without_a_recipient_stays_on_the_graph() {
    let votes =
        json!({ "owner_address": OWNER, "votes": [{ "vote_address": OTHER, "vote_count": 3 }] });
    let found = on_tron(&system("VoteWitnessContract", votes), &json!({ "id": KEY }));

    assert_eq!(found.outcome, Outcome::Applied);
    assert_eq!(found.inner_calls, InnerCalls::NoCode);
    assert!(found.unrecognized().is_empty());
    let [vote] = found.links() else {
        panic!("{:?}", found.links());
    };
    assert_eq!(vote.kind, NativeKind::Operation);
    assert!(vote.from.is_some());
    assert_eq!(vote.to, None);
    assert_eq!(vote.amount, None);
    let NativeDetail::Tron(TronDetail::Contract {
        contract,
        parameters,
        ..
    }) = &vote.detail
    else {
        panic!("{:?}", vote.detail);
    };
    assert_eq!(contract, "VoteWitnessContract");
    assert!(parameters.text.contains("vote_count"));
}

#[test]
fn staking_names_its_resource_and_a_withdrawal_comes_from_the_network() {
    let freeze = json!({ "owner_address": OWNER, "frozen_balance": 7, "resource": "ENERGY" });
    let found = on_tron(
        &system("FreezeBalanceV2Contract", freeze),
        &json!({ "id": KEY }),
    );
    let link = &found.links()[0];
    assert_eq!(link.amount.as_ref().unwrap().amount, U256::from(7u8));
    assert!(matches!(
        &link.detail,
        NativeDetail::Tron(TronDetail::Contract { resource: Some(resource), .. }) if resource == "ENERGY"
    ));

    let withdraw = system("WithdrawBalanceContract", json!({ "owner_address": OWNER }));
    let found = on_tron(&withdraw, &json!({ "id": KEY, "withdraw_amount": 12 }));
    let [_, credit] = found.links() else {
        panic!("{:?}", found.links());
    };
    assert_eq!(credit.kind, NativeKind::Transfer);
    assert_eq!(credit.from, None);
    assert!(credit.to.is_some());
    assert_eq!(credit.origin.part, OriginPart::Receipt);
    assert_eq!(credit.origin.path, "receipt.withdraw_amount");
}

#[test]
fn an_operation_nobody_knows_is_shown_and_called_unknown() {
    let tx = system(
        "TeleportContract",
        json!({ "owner_address": OWNER, "x": 1 }),
    );
    let found = on_tron(&tx, &Value::Null);
    assert_eq!(found.links().len(), 1);
    assert_eq!(found.unrecognized()[0].puzzle, Puzzle::UnknownOperation);
    assert!(
        found.unrecognized()[0]
            .raw
            .text
            .contains("TeleportContract")
    );
    assert!(!found.receipt_stored);
    assert_eq!(found.inner_calls, InnerCalls::NotStored);
}

#[test]
fn a_reverted_tron_call_undoes_everything_and_tells_why() {
    let (mut tx, mut info) = saved(include_str!("native/tron_token_payout.json"));
    tx["ret"][0]["contractRet"] = json!("REVERT");
    info["resMessage"] = json!(hex::encode("REVERT opcode executed"));
    let found = on_tron(&tx, &info);
    assert_eq!(found.outcome, Outcome::Undone);
    assert!(
        found
            .links()
            .iter()
            .all(|link| link.outcome == Outcome::Undone)
    );
    let NativeDetail::Tron(TronDetail::Transaction(detail)) = &found.detail else {
        panic!("{:?}", found.detail);
    };
    assert_eq!(detail.result.as_deref(), Some("REVERT"));
    assert_eq!(
        detail.revert_reason.as_deref(),
        Some("REVERT opcode executed")
    );
}

fn traced() -> Value {
    json!({ "txHash": format!("0x{KEY}"), "result": {
        "type": "CALL", "from": account(1), "to": account(2), "value": "0x9", "input": "0x01020304",
        "calls": [
            { "type": "CALL", "from": account(2), "to": account(3), "value": "0x4", "error": "out of gas",
              "calls": [{ "type": "CALL", "from": account(3), "to": account(4), "value": "0x3" }] },
            { "type": "DELEGATECALL", "from": account(2), "to": account(5), "value": "0x9", "input": "0xaabbccdd" },
            { "type": "CREATE2", "from": account(2), "to": account(6), "value": "0x0", "input": "0x60" },
            { "type": "TELEPORT", "from": account(2), "to": account(7) }
        ]
    }})
}

fn call_of(value: &str, to: Value, input: &str) -> Value {
    json!({ "from": account(1), "to": to, "value": value, "input": input })
}

#[test]
fn inner_calls_keep_order_depth_and_what_was_undone() {
    let tx = call_of("0x9", json!(account(2)), "0x01020304");
    let receipt = json!({ "status": "0x1", "logs": [] });
    let found = ethereum(&tx, &receipt, &traced());

    assert_eq!(found.inner_calls, InnerCalls::Stored);
    let told: Vec<_> = found
        .links()
        .iter()
        .map(|link| {
            (
                link.origin.path.as_str(),
                link.kind,
                link.amount.as_ref().map(|told| told.amount.to::<u64>()),
                link.outcome,
            )
        })
        .collect();
    assert_eq!(
        told,
        [
            ("tx.value", NativeKind::Call, Some(9), Outcome::Applied),
            (
                "trace.result.calls[0]",
                NativeKind::Transfer,
                Some(4),
                Outcome::Undone
            ),
            (
                "trace.result.calls[0].calls[0]",
                NativeKind::Transfer,
                Some(3),
                Outcome::Undone
            ),
            (
                "trace.result.calls[1]",
                NativeKind::Call,
                None,
                Outcome::Applied
            ),
            (
                "trace.result.calls[2]",
                NativeKind::Creation,
                None,
                Outcome::Applied
            ),
        ]
    );
    let [strange] = found.unrecognized() else {
        panic!("{:?}", found.unrecognized());
    };
    assert_eq!(strange.puzzle, Puzzle::UnknownCall);
    assert_eq!(strange.origin.index, Some(4));
}

#[test]
fn flat_dataset_traces_read_like_nested_ones() {
    let step = |at: Value, kind: &str, to: u8, value: &str| json!({ "type": "call", "callType": kind, "traceAddress": at, "from": account(1), "to": account(to), "value": value });
    let mut broken = step(json!([0]), "call", 3, "0x4");
    broken["error"] = json!("Reverted");
    let trace = json!([
        step(json!("0,0"), "call", 4, "0x3"),
        broken,
        step(Value::Null, "call", 2, "0x9"),
        step(json!([1]), "staticcall", 5, "0x0"),
        step(json!([2]), "call", 6, "0x20000000000001"),
    ]);
    let tx = call_of("0x9", json!(account(2)), "0x01020304");
    let found = ethereum(&tx, &json!({ "status": "0x1", "logs": [] }), &trace);
    let told: Vec<_> = found.links()[1..]
        .iter()
        .map(|link| (link.origin.path.as_str(), link.outcome))
        .collect();
    assert_eq!(
        told,
        [
            ("trace[1]", Outcome::Undone),
            ("trace[0]", Outcome::Undone),
            ("trace[3]", Outcome::Applied),
            ("trace[4]", Outcome::Applied),
        ]
    );
    assert!(found.links()[1].amount.as_ref().unwrap().exact);
    assert!(!found.links()[4].amount.as_ref().unwrap().exact);
}

#[test]
fn a_reverted_ethereum_call_undoes_its_value_and_tells_why() {
    let tx = call_of("0x9", json!(account(2)), "0x01020304");
    let trace = json!({ "type": "CALL", "from": account(1), "to": account(2), "error": "execution reverted", "revertReason": "paused" });
    let found = ethereum(&tx, &json!({ "status": "0x0", "logs": [] }), &trace);
    assert_eq!(found.outcome, Outcome::Undone);
    assert_eq!(found.links()[0].outcome, Outcome::Undone);
    assert!(matches!(
        &found.detail,
        NativeDetail::Evm(EvmDetail::Transaction(detail)) if detail.revert_reason.as_deref() == Some("paused")
    ));
}

#[test]
fn a_creation_points_at_its_contract_and_admits_a_missing_one() {
    let tx = call_of("0x0", Value::Null, "0x6001");
    let made = json!({ "status": "0x1", "logs": [], "contractAddress": account(9) });
    let found = ethereum(&tx, &made, &Value::Null);
    assert_eq!(found.links()[0].kind, NativeKind::Creation);
    assert_eq!(shown(&found.links()[0].to), account(9));
    assert!(found.unrecognized().is_empty());

    let nameless = json!({ "status": "0x1", "logs": [], "contractAddress": null });
    let found = ethereum(&tx, &nameless, &Value::Null);
    assert_eq!(found.links().len(), 1);
    assert_eq!(
        found.unrecognized()[0].puzzle,
        Puzzle::Malformed("contractAddress")
    );
}

#[test]
fn a_single_item_is_told_apart_from_an_amount() {
    let tx = call_of("0x0", json!(account(2)), "0x01020304");
    let receipt = json!({ "status": "0x1", "logs": [
        { "address": account(8), "topics": [TRANSFER, word(1), word(2), format!("0x{:064x}", 77)], "data": "0x" },
        { "address": account(8), "topics": [TRANSFER, format!("0x{}", "11".repeat(32)), word(2)], "data": format!("0x{:064x}", 1) },
        { "address": account(8), "topics": [TRANSFER], "data": "0x" },
        { "address": account(8), "topics": "none", "data": "0x" }
    ]});
    let found = ethereum(&tx, &receipt, &Value::Null);
    let item = found.links()[1].amount.as_ref().unwrap();
    assert_eq!(
        (item.item, item.amount),
        (Some(U256::from(77u8)), U256::from(1u8))
    );
    assert_eq!(found.unrecognized().len(), 3);
    assert!(
        found
            .unrecognized()
            .iter()
            .all(|log| log.puzzle == Puzzle::Malformed("log"))
    );
}

#[test]
fn broken_data_is_shown_and_never_panics() {
    let odd = [
        Value::Null,
        json!("{\"cut"),
        json!(7),
        json!([]),
        json!({}),
        json!({ "from": 1, "to": [], "value": "0xzz", "input": 5, "logs": {}, "status": "x", "calls": 3, "type": 4 }),
        json!({ "raw_data": "x" }),
        json!({ "raw_data": { "contract": [null, 5, { "type": 3, "parameter": [] }], "data": "zz" } }),
        json!({ "internal_transactions": [null, 1, { "callValueInfo": 4 }], "log": [null, "x"], "receipt": 1 }),
        json!({ "internal_transactions": "x", "log": 4, "resMessage": "ы", "contractResult": ["zz"] }),
        json!([{ "traceAddress": "a,b" }, { "traceAddress": null }, { "traceAddress": [] }, 5]),
        json!({ "type": "CALL", "calls": [null, 5, { "type": "CALL", "to": "ы" }] }),
    ];
    for tx in &odd {
        for receipt in &odd {
            for trace in &odd {
                let found = ethereum(tx, receipt, trace);
                assert!(!found.unrecognized().is_empty(), "{tx} {receipt} {trace}");
            }
            let found = on_tron(tx, receipt);
            assert!(!found.unrecognized().is_empty(), "{tx} {receipt}");
        }
    }
}

#[test]
fn a_transaction_with_an_unreadable_hash_is_still_there() {
    let found = tron::read(&RawParts {
        chain: TRON_MAINNET,
        key: "not a hash",
        place: NativePlace {
            block: 1,
            index: 0,
            timestamp: None,
        },
        tx: &system(
            "TransferContract",
            json!({ "owner_address": OWNER, "to_address": OTHER, "amount": 1 }),
        ),
        receipt: &json!({ "id": "x" }),
        trace: &Value::Null,
    });
    assert_eq!(found.links().len(), 1);
    assert_eq!(found.unrecognized()[0].puzzle, Puzzle::Malformed("hash"));
}

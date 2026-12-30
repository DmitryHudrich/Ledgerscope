use alloy_primitives::{B256, U256};
use domain::{
    chain::{Bucket, ChainFamily},
    native::{
        InnerCalls, Memo, NativeAmount, NativeDetail, NativeKind, NativeTransaction, Origin,
        Outcome, Puzzle, RawText, TronDetail, TronTx,
    },
};
use serde_json::Value;

use super::{RawParts, Reader, both, bytes, clean, quantity, revert_text, selector, small};

const SUCCESS: &str = "SUCCESS";
const FAILED: &str = "FAILED";
const SHIELDED: &str = "ShieldedTransferContract";
const RECIPIENTS: [&str; 4] = [
    "to_address",
    "receiver_address",
    "account_address",
    "contract_address",
];
const CREDITS: [&str; 3] = [
    "withdraw_amount",
    "withdraw_expire_amount",
    "unfreeze_amount",
];
const SYSTEM: [&str; 35] = [
    "AccountCreateContract",
    "AccountPermissionUpdateContract",
    "AccountUpdateContract",
    "AssetIssueContract",
    "CancelAllUnfreezeV2Contract",
    "ClearABIContract",
    "DelegateResourceContract",
    "ExchangeCreateContract",
    "ExchangeInjectContract",
    "ExchangeTransactionContract",
    "ExchangeWithdrawContract",
    "FreezeBalanceContract",
    "FreezeBalanceV2Contract",
    "MarketCancelOrderContract",
    "MarketSellAssetContract",
    "ParticipateAssetIssueContract",
    "ProposalApproveContract",
    "ProposalCreateContract",
    "ProposalDeleteContract",
    "SetAccountIdContract",
    SHIELDED,
    "UnDelegateResourceContract",
    "UnfreezeAssetContract",
    "UnfreezeBalanceContract",
    "UnfreezeBalanceV2Contract",
    "UpdateAssetContract",
    "UpdateBrokerageContract",
    "UpdateEnergyLimitContract",
    "UpdateSettingContract",
    "VoteAssetContract",
    "VoteWitnessContract",
    "WithdrawBalanceContract",
    "WithdrawExpireUnfreezeContract",
    "WitnessCreateContract",
    "WitnessUpdateContract",
];

struct Paid {
    amount: NativeAmount,
    path: String,
}

pub fn read(parts: &RawParts<'_>) -> NativeTransaction {
    let reader = Reader {
        chain: parts.chain,
        family: ChainFamily::Tron,
    };
    let (tx, info) = (parts.tx, parts.receipt);
    let result = tx["ret"][0]["contractRet"]
        .as_str()
        .or_else(|| info["receipt"]["result"].as_str());
    let outcome = match result {
        Some(SUCCESS) => Outcome::Applied,
        Some(_) => Outcome::Undone,
        None if info["result"] == FAILED => Outcome::Undone,
        None if info.is_object() => Outcome::Applied,
        None => Outcome::Unknown,
    };
    let raw_data = &tx["raw_data"];
    let note = memo(&raw_data["data"]);
    let summary = TronTx {
        result: result.map(clean),
        revert_reason: (outcome == Outcome::Undone)
            .then(|| reason_of(info))
            .flatten(),
        note: note.clone(),
        fee: info.is_object().then(|| zeroed(&info["fee"])).flatten(),
        fee_limit: small(&raw_data["fee_limit"]),
        energy_used: small(&info["receipt"]["energy_usage_total"]),
        bandwidth_used: small(&info["receipt"]["net_usage"]),
    };
    let mut found = parts.start(NativeDetail::Tron(TronDetail::Transaction(summary)));
    found.outcome = outcome;

    if note.is_none() && !raw_data["data"].is_null() {
        found.puzzle(
            Origin::transaction("tx.raw_data.data"),
            Puzzle::Malformed("note"),
            None,
            raw_data["data"].to_string(),
        );
    }
    if !info.is_null() && !info.is_object() {
        found.puzzle(
            Origin::receipt("receipt"),
            Puzzle::Malformed("receipt"),
            None,
            info.to_string(),
        );
    }

    let mut runs_code = false;
    match raw_data["contract"]
        .as_array()
        .filter(|list| !list.is_empty())
    {
        Some(contracts) => {
            for (at, contract) in contracts.iter().enumerate() {
                let path = format!("tx.raw_data.contract[{at}]");
                runs_code |= operation(&reader, &mut found, parts, contract, &path, at == 0);
            }
        }
        None => found.puzzle(
            Origin::transaction("tx.raw_data.contract"),
            Puzzle::Malformed("contract"),
            None,
            tx.to_string(),
        ),
    }

    let calls = &info["internal_transactions"];
    found.inner_calls = match calls {
        Value::Array(_) => InnerCalls::Stored,
        _ if info.is_object() && !runs_code => InnerCalls::NoCode,
        _ => InnerCalls::NotStored,
    };
    match calls {
        Value::Null => {}
        Value::Array(calls) => {
            for (index, call) in (0..).zip(calls) {
                inner_call(&reader, &mut found, index, call, outcome);
            }
        }
        other => found.puzzle(
            Origin::receipt("receipt.internal_transactions"),
            Puzzle::Malformed("internal_transactions"),
            None,
            other.to_string(),
        ),
    }

    reader.logs(&mut found, &info["log"], "receipt.log", outcome, log_detail);
    found
}

fn log_detail(_: &Value, topic: Option<B256>) -> NativeDetail {
    NativeDetail::Tron(TronDetail::Log { topic })
}

fn zeroed(value: &Value) -> Option<u64> {
    if value.is_null() {
        Some(0)
    } else {
        small(value)
    }
}

fn memo(value: &Value) -> Option<Memo> {
    let raw = value.as_str().filter(|raw| !raw.is_empty())?;
    let decoded = hex::decode(raw).ok()?;
    let RawText { text: hex, .. } = RawText::new(raw.to_owned());
    Some(Memo {
        hex,
        text: std::str::from_utf8(&decoded).ok().map(clean),
    })
}

fn reason_of(info: &Value) -> Option<String> {
    bytes(&info["contractResult"][0])
        .and_then(|output| revert_text(&output))
        .or_else(|| memo(&info["resMessage"])?.text)
}

fn issued_id(value: &Value) -> Option<String> {
    let raw = value.as_str().filter(|raw| !raw.is_empty())?;
    Some(
        hex::decode(raw)
            .ok()
            .and_then(|decoded| String::from_utf8(decoded).ok())
            .unwrap_or_else(|| raw.to_owned()),
    )
}

fn token_id(value: &Value) -> Option<String> {
    match value {
        Value::Number(id) => Some(id.to_string()),
        Value::String(id) if !id.is_empty() => Some(id.clone()),
        _ => None,
    }
}

fn resource_of(contract: &str, value: &Value) -> Option<String> {
    let staking = matches!(
        contract,
        "DelegateResourceContract"
            | "UnDelegateResourceContract"
            | "FreezeBalanceContract"
            | "FreezeBalanceV2Contract"
            | "UnfreezeBalanceContract"
            | "UnfreezeBalanceV2Contract"
    );
    staking.then(|| match &value["resource"] {
        Value::Null => "BANDWIDTH".to_owned(),
        Value::Number(code) if code.as_u64() == Some(0) => "BANDWIDTH".to_owned(),
        Value::Number(code) if code.as_u64() == Some(1) => "ENERGY".to_owned(),
        Value::Number(code) if code.as_u64() == Some(2) => "TRON_POWER".to_owned(),
        Value::String(name) => clean(name),
        other => clean(&other.to_string()),
    })
}

fn stake_field(contract: &str) -> Option<&'static str> {
    match contract {
        "FreezeBalanceContract" | "FreezeBalanceV2Contract" => Some("frozen_balance"),
        "UnfreezeBalanceV2Contract" => Some("unfreeze_balance"),
        "DelegateResourceContract" | "UnDelegateResourceContract" => Some("balance"),
        "ParticipateAssetIssueContract" => Some("amount"),
        _ => None,
    }
}

fn paid(
    found: &mut NativeTransaction,
    value: &Value,
    path: String,
    at: Option<&Bucket>,
    amount: impl FnOnce(U256) -> NativeAmount,
) -> Option<Paid> {
    let told = if value.is_null() {
        Some(U256::ZERO)
    } else {
        quantity(value)
    };
    match told {
        Some(told) => Some(Paid {
            amount: amount(told),
            path,
        }),
        None => {
            found.puzzle(
                Origin::transaction(path),
                Puzzle::Malformed("amount"),
                at.cloned(),
                value.to_string(),
            );
            None
        }
    }
}

fn operation(
    reader: &Reader,
    found: &mut NativeTransaction,
    parts: &RawParts<'_>,
    contract: &Value,
    path: &str,
    first: bool,
) -> bool {
    let info = parts.receipt;
    let outcome = found.outcome;
    let value = &contract["parameter"]["value"];
    let fields = format!("{path}.parameter.value");
    let name = contract["type"].as_str().map(clean);
    let kind = name.as_deref().unwrap_or_default();
    if first {
        found.operation.clone_from(&name);
    }

    let from = reader.party(&value["owner_address"]);
    if from.is_none() && !(kind == SHIELDED && value["owner_address"].is_null()) {
        found.puzzle(
            Origin::transaction(format!("{fields}.owner_address")),
            Puzzle::Malformed("owner_address"),
            None,
            contract.to_string(),
        );
    }
    let recipient = RECIPIENTS
        .into_iter()
        .find(|field| !value[*field].is_null() && value[*field] != "");
    let to = recipient.and_then(|field| {
        reader.told_party(found, &value[field], field, || {
            Origin::transaction(format!("{fields}.{field}"))
        })
    });
    let detail = NativeDetail::Tron(TronDetail::Contract {
        contract: name.clone().unwrap_or_default(),
        selector: selector(&value["data"]),
        resource: resource_of(kind, value),
        parameters: RawText::new(value.to_string()),
    });
    let at = from.as_ref();

    let (link, to, sent) = match kind {
        "TransferContract" => (
            NativeKind::Transfer,
            to,
            paid(
                found,
                &value["amount"],
                format!("{fields}.amount"),
                at,
                |amount| reader.coins(amount),
            ),
        ),
        "TransferAssetContract" => {
            let id = issued_id(&value["asset_name"]);
            if id.is_none() {
                found.puzzle(
                    Origin::transaction(format!("{fields}.asset_name")),
                    Puzzle::Malformed("asset_name"),
                    from.clone(),
                    value["asset_name"].to_string(),
                );
            }
            let sent = id.and_then(|id| {
                paid(
                    found,
                    &value["amount"],
                    format!("{fields}.amount"),
                    at,
                    |amount| reader.issued(id, amount),
                )
            });
            (NativeKind::Transfer, to, sent)
        }
        "TriggerSmartContract" => {
            let sent = paid(
                found,
                &value["call_value"],
                format!("{fields}.call_value"),
                at,
                |amount| reader.coins(amount),
            );
            (NativeKind::Call, to, some_moved(sent))
        }
        "CreateSmartContract" => {
            let (told, created_path) = if info["contract_address"].is_null() {
                (&parts.tx["contract_address"], "tx.contract_address")
            } else {
                (&info["contract_address"], "receipt.contract_address")
            };
            let created = reader.told_party(found, told, "contract_address", || {
                Origin::receipt(created_path)
            });
            if told.is_null() && outcome == Outcome::Applied {
                found.puzzle(
                    Origin::receipt(created_path),
                    Puzzle::Malformed("contract_address"),
                    from.clone(),
                    Value::Null.to_string(),
                );
            }
            let sent = paid(
                found,
                &value["new_contract"]["call_value"],
                format!("{fields}.new_contract.call_value"),
                at,
                |amount| reader.coins(amount),
            );
            (NativeKind::Creation, created, some_moved(sent))
        }
        kind => {
            if !SYSTEM.contains(&kind) {
                found.puzzle(
                    Origin::transaction(path),
                    Puzzle::UnknownOperation,
                    from.clone(),
                    contract.to_string(),
                );
            }
            let sent = stake_field(kind).and_then(|field| {
                paid(
                    found,
                    &value[field],
                    format!("{fields}.{field}"),
                    at,
                    |amount| reader.coins(amount),
                )
            });
            (NativeKind::Operation, to, sent)
        }
    };

    let runs_code = matches!(link, NativeKind::Call | NativeKind::Creation);
    let (amount, origin) = match sent {
        Some(sent) => (Some(sent.amount), sent.path),
        None => (None, path.to_owned()),
    };
    found.link(
        Origin::transaction(origin),
        link,
        (from.clone(), to.clone()),
        amount,
        outcome,
        detail.clone(),
    );

    if runs_code && let Some(id) = token_id(&value["token_id"]).filter(|id| id != "0") {
        let sent = paid(
            found,
            &value["call_token_value"],
            format!("{fields}.call_token_value"),
            at,
            |amount| reader.issued(id, amount),
        );
        if let Some(sent) = some_moved(sent) {
            found.link(
                Origin::transaction(sent.path),
                NativeKind::Transfer,
                (from.clone(), to),
                Some(sent.amount),
                outcome,
                detail.clone(),
            );
        }
    }

    if first {
        for field in CREDITS {
            match quantity(&info[field]) {
                Some(amount) if !amount.is_zero() => found.link(
                    Origin::receipt(format!("receipt.{field}")),
                    NativeKind::Transfer,
                    (None, from.clone()),
                    Some(reader.coins(amount)),
                    outcome,
                    detail.clone(),
                ),
                None if !info[field].is_null() => found.puzzle(
                    Origin::receipt(format!("receipt.{field}")),
                    Puzzle::Malformed(field),
                    from.clone(),
                    info[field].to_string(),
                ),
                _ => {}
            }
        }
    }
    runs_code
}

fn some_moved(sent: Option<Paid>) -> Option<Paid> {
    sent.filter(|sent| !sent.amount.amount.is_zero())
}

fn inner_call(
    reader: &Reader,
    found: &mut NativeTransaction,
    index: u32,
    call: &Value,
    outcome: Outcome,
) {
    let path = format!("receipt.internal_transactions[{index}]");
    let from = reader.party(&call["caller_address"]);
    let to = reader.party(&call["transferTo_address"]);
    for (field, party) in [("caller_address", &from), ("transferTo_address", &to)] {
        if party.is_none() {
            found.puzzle(
                Origin::inner_call(index, format!("{path}.{field}")),
                Puzzle::Malformed(field),
                from.clone().or_else(|| to.clone()),
                call.to_string(),
            );
        }
    }
    let note = memo(&call["note"]);
    let rejected = call["rejected"] == Value::Bool(true);
    let kind = match note.as_ref().and_then(|note| note.text.as_deref()) {
        None | Some("call") => NativeKind::Call,
        Some("create" | "create2") => NativeKind::Creation,
        Some("suicide") => NativeKind::Transfer,
        Some(_) => NativeKind::Operation,
    };
    let detail = NativeDetail::Tron(TronDetail::InnerCall {
        hash: call["hash"].as_str().map(clean),
        note,
        rejected,
    });

    let mut moved = Vec::new();
    for (at, value) in call["callValueInfo"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let path = format!("{path}.callValueInfo[{at}].callValue");
        match quantity(&value["callValue"]) {
            Some(amount) if amount.is_zero() => {}
            Some(amount) => moved.push((
                path,
                match token_id(&value["tokenId"]) {
                    Some(id) => reader.issued(id, amount),
                    None => reader.coins(amount),
                },
            )),
            None if value["callValue"].is_null() => {}
            None => found.puzzle(
                Origin::inner_call(index, path),
                Puzzle::Malformed("callValue"),
                from.clone(),
                value.to_string(),
            ),
        }
    }
    let mut link = |path: String, amount: Option<NativeAmount>| {
        found.link(
            Origin::inner_call(index, path),
            kind,
            (from.clone(), to.clone()),
            amount,
            both(outcome, rejected),
            detail.clone(),
        );
    };
    if moved.is_empty() {
        link(path, None);
    } else {
        for (path, amount) in moved {
            link(path, Some(amount));
        }
    }
}

use std::{fs, path::PathBuf};

use alloy_primitives::{Bytes, TxHash, U256};
use serde_json::Value;

use application::{
    crossings::{Crossing, Side, read},
    eth::flows,
    taint::TxFlow,
};
use domain::{
    chain::{ETHEREUM, TRON_MAINNET as TRON},
    eth::{EthLog, EthReceipt, EthTx, MinedTx},
};

fn mined(name: &str) -> (u64, MinedTx) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/bridges")
        .join(format!("{name}.json"));
    let raw: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    let logs = raw["logs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|log| {
            EthLog::new(
                text(&log["address"]).parse().unwrap(),
                log["topics"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|topic| text(topic).parse().unwrap())
                    .collect(),
                text(&log["data"]).parse::<Bytes>().unwrap(),
            )
        })
        .collect();
    let tx = EthTx::builder()
        .tx_hash(text(&raw["hash"]).parse::<TxHash>().unwrap())
        .block_number(1)
        .timestamp(1)
        .amount(U256::ZERO)
        .from(text(&raw["from"]).parse().unwrap())
        .to(text(&raw["to"]).parse().unwrap())
        .data(Bytes::new())
        .build();
    let chain = if name.ends_with("tron") {
        TRON
    } else {
        ETHEREUM
    };
    (chain, MinedTx::new(tx, EthReceipt::new(true, None, logs)))
}

fn crossing(name: &str) -> (Crossing, TxFlow) {
    let (chain, mined) = mined(name);
    let found = read(chain, &mined);
    assert_eq!(found.len(), 1, "{name}: {found:?}");
    (
        found[0].clone(),
        flows::read(chain, &mined, &[], None).unwrap(),
    )
}

fn pair(protocol: &str, from: &str, to: &str) -> (Crossing, Crossing) {
    let place = |chain: &str| if chain == "tron" { "tron" } else { "ethereum" };
    let short = |chain: &str| if chain == "tron" { "tron" } else { "eth" };
    let route = format!("{protocol}-{}-{}", short(from), short(to));
    let (sent, mut leaving) = crossing(&format!("{route}.source.{}", place(from)));
    let (got, mut coming) = crossing(&format!("{route}.destination.{}", place(to)));
    assert_eq!((sent.side, got.side), (Side::Departure, Side::Arrival));
    assert_eq!(sent.order(), got.order(), "{route}");
    let far = if to == "tron" { TRON } else { ETHEREUM };
    assert_eq!(
        sent.network.as_ref().and_then(|known| known.chain),
        Some(far)
    );
    assert!(
        sent.thread(&mut leaving),
        "{route}: the departure is not tied"
    );
    let tied = leaving
        .moves
        .iter()
        .filter(|moved| moved.to == sent.bucket())
        .count();
    assert_eq!(tied, 1);
    if protocol != "butter" {
        assert!(got.thread(&mut coming), "{route}: the arrival is not tied");
        let tied = coming
            .moves
            .iter()
            .filter(|moved| moved.from == got.bucket())
            .count();
        assert_eq!(tied, 1);
    }
    (sent, got)
}

#[test]
fn real_orders_meet_on_both_chains() {
    for protocol in ["oft", "dln", "across", "symbiosis"] {
        pair(protocol, "ethereum", "tron");
        pair(protocol, "tron", "ethereum");
    }
    pair("butter", "ethereum", "tron");
    pair("allbridge", "tron", "ethereum");
}

#[test]
fn a_departure_names_who_gets_the_money() {
    let (sent, got) = pair("oft", "ethereum", "tron");
    let shown = domain::chain::ChainAddress::of_eth(TRON, &got.party.unwrap()).to_string();
    assert!(shown.starts_with('T'));
    assert_eq!(sent.recipient, Some(shown));
    assert_eq!(sent.amount, got.amount);
}

#[test]
fn a_thorchain_deposit_names_its_destination() {
    let (sent, mut flow) = crossing("thorchain-eth-tron.source.ethereum");
    assert_eq!(sent.network.as_ref().unwrap().chain, Some(TRON));
    assert_eq!(
        sent.recipient.as_deref(),
        Some("TCAcKbUtLPDcT8Ti7N596b459tLh2PEksv")
    );
    assert!(sent.thread(&mut flow));
}

#[test]
fn an_order_from_an_unknown_contract_proves_nothing() {
    for name in [
        "oft-eth-tron.source.ethereum",
        "oft-eth-tron.destination.tron",
        "dln-eth-tron.source.ethereum",
        "across-eth-tron.source.ethereum",
        "symbiosis-eth-tron.source.ethereum",
    ] {
        let (chain, real) = mined(name);
        let logs = real
            .receipt()
            .logs()
            .iter()
            .map(|log| {
                EthLog::new(
                    domain::eth::EthAddress::from([0xee; 20]),
                    log.topics().to_vec(),
                    log.data().clone(),
                )
            })
            .collect();
        let forged = MinedTx::new(real.tx().clone(), EthReceipt::new(true, None, logs));
        assert!(read(chain, &forged).is_empty(), "{name}");
    }
}

#[test]
fn cut_logs_are_skipped() {
    for entry in
        fs::read_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/bridges")).unwrap()
    {
        let name = entry.unwrap().file_name().into_string().unwrap();
        let (chain, real) = mined(name.trim_end_matches(".json"));
        for length in [0, 31, 64, 96, 160] {
            let logs = real
                .receipt()
                .logs()
                .iter()
                .map(|log| {
                    let mut data = log.data().to_vec();
                    data.truncate(length);
                    EthLog::new(*log.address(), log.topics().to_vec(), Bytes::from(data))
                })
                .collect();
            let cut = MinedTx::new(real.tx().clone(), EthReceipt::new(true, None, logs));
            let _ = read(chain, &cut);
        }
    }
}

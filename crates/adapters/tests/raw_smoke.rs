use std::sync::Arc;

use adapters::eth::{
    ClickhouseTxRepository, ETHEREUM, NodeData, RawArchive, RawBlock, RawFilter, RawSource, RawTx,
};
use alloy_primitives::TxHash;
use application::crossings::{CrossingKey, CrossingStore, Side};
use domain::chain::CrossingId;
use reqwest::{Client, Url};
use serde_json::{Value, json};

struct Fixed;

#[async_trait::async_trait]
impl RawSource for Fixed {
    async fn raw_blocks(&self, from: u64, to: u64) -> std::io::Result<Vec<RawBlock>> {
        Ok((from..=to)
            .map(|number| RawBlock {
                number,
                header: json!({ "number": number, "miner": "m" }),
                txs: vec![RawTx {
                    tx_hash: format!("{number:064x}"),
                    index: 0,
                    tx: json!({ "nonce": "0x1", "gasPrice": "0x2", "from": if number % 2 == 0 { format!("0x{}", "AB".repeat(20)) } else { "0x0".to_owned() } }),
                    receipt: json!({ "gasUsed": "0x5208" }),
                }],
            })
            .collect())
    }
}

struct Hanging;

#[async_trait::async_trait]
impl RawSource for Hanging {
    async fn raw_blocks(&self, _from: u64, _to: u64) -> std::io::Result<Vec<RawBlock>> {
        std::future::pending().await
    }
}

#[tokio::test]
async fn raw_data_is_backfilled_once_and_read_back() {
    let Ok(url) = std::env::var("LEDGERSCOPE_TEST_CLICKHOUSE_URL") else {
        return;
    };
    let secret =
        |name: &str, fallback: &str| std::env::var(name).unwrap_or_else(|_| fallback.to_owned());
    let store = ClickhouseTxRepository::new(
        Client::new(),
        Url::parse(&url).unwrap(),
        format!("ledgerscope_raw_test_{}", std::process::id()),
        secret("LEDGERSCOPE_TEST_CLICKHOUSE_USER", "default"),
        secret("LEDGERSCOPE_TEST_CLICKHOUSE_PASSWORD", ""),
    )
    .for_chain(ETHEREUM);
    store.ensure_schema().await.unwrap();
    let archive = Arc::new(RawArchive::new(Arc::new(Fixed), store.clone()));

    assert!(archive.start(10, 55, false, false));
    while archive.status().running {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let status = archive.status();
    assert_eq!((status.done, status.total, status.failed), (46, 46, 0));
    assert_eq!(store.raw_saved(10, 55).await.unwrap().len(), 46);
    let ranges = archive.coverage().await.unwrap();
    assert_eq!(ranges.raw, [(10, 55)]);
    assert!(ranges.traces.is_empty() && ranges.indexed.is_empty());

    let found = archive
        .transaction(&format!("0x{:064x}", 12), None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.tx["gasPrice"], "0x2");
    assert_eq!(found.header["miner"], "m");
    assert_eq!(found.trace, Value::Null);
    let asked = archive
        .transaction(&format!("{:064x}", 99), Some(99))
        .await
        .unwrap();
    assert_eq!(asked.unwrap().block_number, 99);
    assert!(
        archive
            .transaction("nonsense'", None)
            .await
            .unwrap()
            .is_none()
    );

    let page = archive
        .page(&RawFilter {
            from_block: Some(10),
            to_block: Some(19),
            limit: 3,
            ..RawFilter::default()
        })
        .await
        .unwrap();
    assert_eq!(
        (page.total, page.stored_blocks, page.rows.len()),
        (10, 10, 3)
    );
    assert_eq!(page.rows[0].block_number, 19);
    let theirs = archive
        .page(&RawFilter {
            address: Some("ab".repeat(20)),
            limit: 100,
            ..RawFilter::default()
        })
        .await
        .unwrap();
    assert_eq!(theirs.total, 23);

    let named = archive
        .page(&RawFilter {
            hashes: Some(vec![format!("0x{:064x}", 11), "junk'".to_owned()]),
            limit: 10,
            ..RawFilter::default()
        })
        .await
        .unwrap();
    assert_eq!((named.total, named.rows[0].block_number), (1, 11));

    let everything = archive
        .page(&RawFilter {
            limit: 1,
            ..RawFilter::default()
        })
        .await
        .unwrap();
    let many = archive
        .page(&RawFilter {
            hashes: Some((0..5000).map(|n| format!("0x{n:064x}")).collect()),
            limit: 100,
            ..RawFilter::default()
        })
        .await
        .unwrap();
    assert_eq!(many.total, everything.total);

    let node = NodeData {
        node: "node.example".to_owned(),
        checked_at: 100,
        head: 1000,
        known: 3,
        served: 1,
        earliest: vec![0],
    };
    store.save_node_data(&node).await.unwrap();
    store
        .save_node_data(&NodeData {
            checked_at: 200,
            ..node.clone()
        })
        .await
        .unwrap();
    let kept = store.node_data().await.unwrap();
    assert_eq!(
        kept,
        [NodeData {
            checked_at: 200,
            ..node
        }]
    );

    let asked = vec![format!("0x{:064x}", 12), format!("0x{:064x}", 500)];
    assert_eq!(archive.missing(&asked).await.unwrap(), asked[1..]);
    assert!(archive.start_blocks(&[502, 500, 500], false, false));
    while archive.status().running {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!((archive.status().done, archive.status().total), (2, 2));
    assert!(archive.missing(&asked).await.unwrap().is_empty());
    assert!(!store.raw_saved(501, 501).await.unwrap().contains(&501));

    let stuck = Arc::new(RawArchive::new(Arc::new(Hanging), store.clone()));
    assert!(stuck.start(900, 905, false, false));
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    stuck.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while stuck.status().running {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(stuck.status().note.as_deref(), Some("cancelled"));
    assert_eq!(stuck.status().failed, 0);

    let own = |number: u64| format!("0x{number:064x}");
    let named = json!([
        { "txHash": own(77), "result": { "type": "CALL" } },
        { "txHash": own(20), "result": { "type": "STATICCALL" } },
        { "txHash": own(20), "result": { "type": "CREATE" } },
    ]);
    let bare = json!([{ "result": { "type": "CALL" } }]);
    store
        .save_raw_traces(&[(20, named), (21, bare)])
        .await
        .unwrap();
    let rows = store
        .raw_rows(&RawFilter {
            from_block: Some(20),
            to_block: Some(22),
            limit: 10,
            ..RawFilter::default()
        })
        .await
        .unwrap();
    let traces = store.raw_traces_of(&rows).await.unwrap();
    assert_eq!(traces.len(), 2);
    assert_eq!(
        traces[&format!("{:064x}", 20)][1]["result"]["type"],
        "CREATE"
    );
    assert_eq!(traces[&format!("{:064x}", 21)]["result"]["type"], "CALL");
}

#[tokio::test]
async fn a_linked_bridge_crossing_is_kept_and_read_back() {
    let Ok(url) = std::env::var("LEDGERSCOPE_TEST_CLICKHOUSE_URL") else {
        return;
    };
    let secret =
        |name: &str, fallback: &str| std::env::var(name).unwrap_or_else(|_| fallback.to_owned());
    let store = ClickhouseTxRepository::new(
        Client::new(),
        Url::parse(&url).unwrap(),
        format!("ledgerscope_links_test_{}", std::process::id()),
        secret("LEDGERSCOPE_TEST_CLICKHOUSE_USER", "default"),
        secret("LEDGERSCOPE_TEST_CLICKHOUSE_PASSWORD", ""),
    );
    store.ensure_schema().await.unwrap();
    store.ensure_schema().await.unwrap();
    let key = CrossingKey {
        order: CrossingId {
            protocol: "across",
            id: [7; 32],
        },
        side: Side::Arrival,
        chain: ETHEREUM,
    };
    assert_eq!(store.known(&key).await.unwrap(), None);
    let tx = TxHash::from([9; 32]);
    store.remember(&key, &tx).await.unwrap();
    store.remember(&key, &tx).await.unwrap();
    assert_eq!(store.known(&key).await.unwrap(), Some(tx));
    let other = CrossingKey {
        side: Side::Departure,
        ..key
    };
    assert_eq!(store.known(&other).await.unwrap(), None);
}

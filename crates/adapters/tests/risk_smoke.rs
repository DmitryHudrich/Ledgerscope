use std::sync::Arc;

use adapters::{
    account::{Argon2Hasher, PgAccounts, RandomTokens},
    eth::{TronGridScreener, crossings::TronCrossings, trongrid},
    risk::{OfacList, PgRisk, TronFreezes},
};
use alloy_primitives::{B256, TxHash, U256};
use application::{
    account::{AccountError, AuthService, CaseService, NewCase, TeamService},
    eth::{
        crossings::{Crossing, CrossingFinder, CrossingProtocol, Side},
        rules::RuleSet,
    },
    registry::{Actor, Gate},
    risk::{
        FreezeEvent, FreezeSource, ListingStore, NewListing, NewRuleSet, NewWatch, OFAC,
        RuleSetService, SanctionsSource, Snapshot, WatchEvent, WatchKind, WatchService, WatchStore,
        listings::ANY_EVM,
    },
};
use domain::{
    account::{CasePriority, Owner, TeamRole},
    eth::{EthAddress, SourceKind, TagSource},
    registry::WatchEventId,
};
use sqlx::{AssertSqlSafe, Connection, PgConnection};
use time::{Duration, OffsetDateTime};

const POSTGRES_URL: &str = "LEDGERSCOPE_TEST_POSTGRES_URL";
const FEEDS: &str = "LEDGERSCOPE_TEST_RISK_FEEDS";
const TRON: u64 = 728_126_428;

fn address(byte: u8) -> EthAddress {
    EthAddress::from([byte; 20])
}

fn at(seconds: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(seconds).unwrap()
}

fn freeze(byte: u8, frozen: bool, seconds: i64) -> FreezeEvent {
    FreezeEvent {
        list: "usdt_blacklist".to_owned(),
        chain_id: TRON,
        address: address(byte),
        frozen,
        at: at(seconds),
        name: "Frozen".to_owned(),
        evidence: "tx".to_owned(),
    }
}

fn edition(name: &str, bytes: &[u8]) -> Snapshot {
    Snapshot {
        edition: name.to_owned(),
        listings: bytes
            .iter()
            .map(|byte| NewListing {
                chain_id: ANY_EVM,
                address: address(*byte),
                name: format!("Entry {byte}"),
                evidence: "sdn".to_owned(),
            })
            .collect(),
    }
}

#[tokio::test]
async fn listings_rules_and_watches_are_kept() {
    let Ok(admin_url) = std::env::var(POSTGRES_URL) else {
        eprintln!("{POSTGRES_URL} is not set, skipping");
        return;
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let database = format!("ledgerscope_risk_test_{nanos}");
    let mut admin = PgConnection::connect(&admin_url).await.unwrap();
    sqlx::query(AssertSqlSafe(format!("create database {database}")))
        .execute(&mut admin)
        .await
        .unwrap();
    let (base, _) = admin_url.rsplit_once('/').unwrap();
    let store = Arc::new(
        PgAccounts::connect(&format!("{base}/{database}"), 4)
            .await
            .unwrap(),
    );
    store.migrate().await.unwrap();
    let risk = Arc::new(PgRisk::new(store.pool().clone()));

    listings(&risk).await;
    rules_and_watches(&store, &risk).await;

    drop(risk);
    drop(store);
    sqlx::query(AssertSqlSafe(format!(
        "drop database if exists {database} with (force)"
    )))
    .execute(&mut admin)
    .await
    .unwrap();
}

async fn listings(risk: &PgRisk) {
    risk.replace(OFAC, &edition("one", &[1, 2]), at(1_000))
        .await
        .unwrap();
    risk.replace(OFAC, &edition("two", &[2, 3]), at(2_000))
        .await
        .unwrap();
    assert_eq!(risk.open_count(OFAC).await.unwrap(), 2);
    let found = risk
        .listed(&[1, ANY_EVM], &[address(1), address(2)])
        .await
        .unwrap();
    let gone = found.iter().find(|one| one.address == address(1)).unwrap();
    let kept = found.iter().find(|one| one.address == address(2)).unwrap();
    assert_eq!(gone.until, Some(at(2_000)));
    assert_eq!((kept.until, kept.first_seen), (None, at(1_000)));

    let round = [
        freeze(7, true, 100),
        freeze(7, false, 200),
        freeze(7, true, 300),
    ];
    for _ in 0..2 {
        risk.apply("tron", &round, "300", at(400)).await.unwrap();
    }
    let found = risk.listed(&[TRON], &[address(7)]).await.unwrap();
    let spans: Vec<_> = found.iter().map(|one| (one.since, one.until)).collect();
    assert_eq!(spans.len(), 2, "{spans:?}");
    assert!(spans.contains(&(Some(at(100)), Some(at(200)))));
    assert!(spans.contains(&(Some(at(300)), None)));

    risk.failed("tron", "busy").await.unwrap();
    let feeds = risk.feeds().await.unwrap();
    let tron = feeds.iter().find(|feed| feed.name == "tron").unwrap();
    assert_eq!((tron.cursor.as_str(), tron.entries), ("300", 2));
    assert_eq!(tron.error.as_deref(), Some("busy"));
}

async fn rules_and_watches(store: &Arc<PgAccounts>, risk: &Arc<PgRisk>) {
    let auth = AuthService::new(
        store.clone(),
        store.clone(),
        Arc::new(Argon2Hasher),
        Arc::new(RandomTokens),
        Duration::days(1),
        true,
    );
    let mut users = Vec::new();
    for name in ["owner", "viewer", "stranger"] {
        users.push(
            auth.register(&format!("{name}@example.com"), name, "a long password 1")
                .await
                .unwrap()
                .user,
        );
    }
    let [owner, viewer, stranger] = users.try_into().unwrap();
    let teams = TeamService::new(store.clone(), store.clone());
    let team = teams.create(&owner, "Desk").await.unwrap().team.id;
    teams
        .add_member(&owner, team, "viewer@example.com", TeamRole::Viewer)
        .await
        .unwrap();
    let gate = Arc::new(Gate::new(
        store.clone(),
        store.clone(),
        Vec::<String>::new(),
    ));
    let rules = RuleSetService::new(risk.clone(), gate);
    let new = || NewRuleSet {
        team: Some(team),
        name: "desk".to_owned(),
        rules: RuleSet::standard().rules,
    };
    let [owner_actor, viewer_actor, stranger_actor] =
        [&owner, &viewer, &stranger].map(|user| Actor::session(user.clone()));
    let first = rules.save(&owner_actor, new()).await.unwrap();
    let second = rules.save(&owner_actor, new()).await.unwrap();
    assert_eq!((first.set.version, second.set.version), (1, 2));
    assert!(rules.save(&viewer_actor, new()).await.is_err());
    let seen = rules.list(&viewer_actor).await.unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].set, second.set);
    assert_eq!(
        rules.get(&viewer_actor, first.id).await.unwrap().set,
        first.set
    );
    assert!(rules.list(&stranger_actor).await.unwrap().is_empty());
    assert!(rules.get(&stranger_actor, first.id).await.is_err());

    let cases = CaseService::new(
        store.clone(),
        store.clone(),
        store.clone(),
        store.clone(),
        store.clone(),
    );
    let case = cases
        .create(
            &owner,
            NewCase {
                owner: Owner::Team(team),
                title: "Bridge".to_owned(),
                description: String::new(),
                priority: CasePriority::Normal,
            },
        )
        .await
        .unwrap()
        .record
        .case
        .id;
    let watches = WatchService::new(risk.clone());
    let wanted = || NewWatch {
        case: Some(case),
        chain_id: TRON,
        addresses: vec![address(7), address(8), address(7)],
        note: "drain".to_owned(),
    };
    assert_eq!(
        watches.add(&cases, &owner_actor, wanted()).await.unwrap(),
        2
    );
    assert_eq!(
        watches.add(&cases, &owner_actor, wanted()).await.unwrap(),
        0
    );
    assert!(matches!(
        watches.add(&cases, &viewer_actor, wanted()).await,
        Err(AccountError::Forbidden(_))
    ));
    assert!(
        watches
            .list(&cases, &stranger_actor, Some(case))
            .await
            .is_err()
    );
    assert!(
        watches
            .list(&cases, &owner_actor, None)
            .await
            .unwrap()
            .is_empty()
    );

    let now = OffsetDateTime::now_utc();
    let due = risk.due(now, 10).await.unwrap();
    assert_eq!(due.len(), 2);
    let watch = &due[0].watch;
    let event = WatchEvent {
        id: WatchEventId::new(),
        watch: watch.id,
        fingerprint: "one".to_owned(),
        kind: WatchKind::ReachedService,
        tx_hash: Some(TxHash::repeat_byte(4)),
        counterparty: Some(address(9)),
        amount: Some(U256::MAX),
        symbol: "USDT".to_owned(),
        decimals: Some(6),
        category: Some("exchange".to_owned()),
        note: String::new(),
        source: TagSource::new(SourceKind::Provider, "TronGrid", 1),
        at: at(5_000),
    };
    for id in [event.id, WatchEventId::new()] {
        let again = WatchEvent {
            id,
            ..event.clone()
        };
        risk.checked(watch.id, now, Some("busy"), &[again])
            .await
            .unwrap();
    }
    let events = watches
        .events(&cases, &viewer_actor, Some(case), 10)
        .await
        .unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].amount, Some(U256::MAX));
    assert_eq!(events[0].kind, WatchKind::ReachedService);
    assert_eq!(risk.due(now, 10).await.unwrap().len(), 1);

    let id = watch.id;
    assert!(
        watches
            .remove(&cases, &owner_actor, None, id)
            .await
            .is_err()
    );
    watches
        .remove(&cases, &owner_actor, Some(case), id)
        .await
        .unwrap();
    assert_eq!(
        watches
            .list(&cases, &viewer_actor, Some(case))
            .await
            .unwrap()
            .len(),
        1
    );
}

fn grid() -> TronGridScreener {
    TronGridScreener::new(
        reqwest::Client::new(),
        trongrid::base_url(TRON).unwrap(),
        None,
    )
}

#[tokio::test]
async fn the_ofac_list_holds_evm_and_tron_addresses() {
    if std::env::var(FEEDS).is_err() {
        eprintln!("{FEEDS} is not set, skipping");
        return;
    }
    let snapshot = OfacList::new(reqwest::Client::new())
        .snapshot()
        .await
        .unwrap();
    let count = |chain| {
        snapshot
            .listings
            .iter()
            .filter(|one| one.chain_id == chain)
            .count()
    };
    eprintln!(
        "edition {}, evm {}, tron {}",
        snapshot.edition,
        count(ANY_EVM),
        count(TRON)
    );
    assert!(!snapshot.edition.is_empty());
    assert!(count(ANY_EVM) > 50 && count(TRON) > 100);
    assert!(snapshot.listings.iter().all(|one| !one.name.is_empty()));
}

#[tokio::test]
async fn tether_freezes_and_a_bridge_order_are_found_on_tron() {
    if std::env::var(FEEDS).is_err() {
        eprintln!("{FEEDS} is not set, skipping");
        return;
    }
    let source = TronFreezes::new(grid());
    let first = source.page("").await.unwrap();
    assert!(first.more && first.events.iter().any(|event| event.frozen));
    let second = source.page(&first.cursor).await.unwrap();
    assert_ne!(first.cursor, second.cursor);

    let info: serde_json::Value = reqwest::Client::new()
        .get("https://api.trongrid.io/v1/contracts/TFG4wBaDQ8sHWWP1ACeSGnoNR6RRzevLPt/events?event_name=OFTSent&limit=1&only_confirmed=true")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let sent = &info["data"][0];
    let id: B256 = sent["result"]["guid"].as_str().unwrap().parse().unwrap();
    let crossing = Crossing {
        protocol: CrossingProtocol::LayerZeroOft,
        id,
        side: Side::Arrival,
        contract: address(1),
        peer: None,
        party: None,
        amount: None,
    };
    let time = sent["block_timestamp"].as_u64().unwrap() / 1_000;
    let found = TronCrossings::new(grid())
        .candidates(&crossing.hunt(time))
        .await
        .unwrap();
    let hash: TxHash = sent["transaction_id"].as_str().unwrap().parse().unwrap();
    assert_eq!(found, vec![hash]);
}

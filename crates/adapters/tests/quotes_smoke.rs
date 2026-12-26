use std::collections::HashMap;

use adapters::{
    eth::ClickhouseTxRepository,
    quotes::{CbrRates, EcbRates, LlamaPrices},
};
use application::eth::{FxSource, FxStore, PriceSource, PriceStore, StoredPrice};
use domain::eth::{EthAddress, FxRate, PricePoint, PricedAsset, UsdPrice};
use reqwest::{Client, Url};

const TRON: u64 = 728_126_428;
const USDT: &str = "TR7NHqjeKQxGTCi8q8ZY4pL8otSzgjLj6t";
const DECEMBER_20_2026: u32 = 20_807;

fn online() -> bool {
    std::env::var("LEDGERSCOPE_TEST_QUOTES").is_ok_and(|value| !value.is_empty())
}

#[tokio::test]
async fn the_market_prices_usdt_on_tron() {
    if !online() {
        return;
    }
    let token = PricedAsset::Token(EthAddress::parse_any(USDT).unwrap());
    let known = PricePoint::new(token, 1_762_000_000);
    let unknown = PricePoint::new(
        PricedAsset::Token(EthAddress::from([0xab; 20])),
        1_762_000_000,
    );

    let answer = LlamaPrices::new(Client::new())
        .prices(TRON, &[known.clone(), unknown.clone()])
        .await;

    assert!(answer.failed.is_empty());
    assert!(answer.found[&known].usd.to_string().starts_with("0.99"));
    assert!(!answer.found.contains_key(&unknown));
}

#[tokio::test]
async fn both_banks_publish_around_a_weekend() {
    if !online() {
        return;
    }
    let from = DECEMBER_20_2026 - 10;
    let ecb = EcbRates::new(Client::new());
    let cbr = CbrRates::new(Client::new());

    let (francs, euros, rubles, tenge) = tokio::join!(
        ecb.published("CHF".parse().unwrap(), from, DECEMBER_20_2026),
        ecb.published("EUR".parse().unwrap(), from, DECEMBER_20_2026),
        cbr.published("RUB".parse().unwrap(), from, DECEMBER_20_2026),
        cbr.published("KZT".parse().unwrap(), from, DECEMBER_20_2026),
    );

    let friday = DECEMBER_20_2026 - 2;
    assert!(francs.unwrap().contains_key(&friday));
    assert!(!euros.unwrap().contains_key(&DECEMBER_20_2026));
    let rubles = rubles.unwrap();
    assert_eq!(rubles[&(friday + 1)].to_string(), "83.4458");
    assert!(!rubles.contains_key(&DECEMBER_20_2026));
    assert!(tenge.unwrap().contains_key(&friday));
}

#[tokio::test]
async fn quotes_survive_clickhouse() {
    let Some(url) = std::env::var("LEDGERSCOPE_TEST_CLICKHOUSE_URL")
        .ok()
        .filter(|url| !url.is_empty())
    else {
        return;
    };
    let store = ClickhouseTxRepository::new(
        Client::new(),
        Url::parse(&url).unwrap(),
        format!("ledgerscope_smoke_quotes_{}", std::process::id()),
        std::env::var("LEDGERSCOPE_TEST_CLICKHOUSE_USER").unwrap_or_else(|_| "default".to_owned()),
        std::env::var("LEDGERSCOPE_TEST_CLICKHOUSE_PASSWORD").unwrap_or_default(),
    );
    store.ensure_schema().await.unwrap();

    let priced = PricePoint::new(PricedAsset::Native, 1_762_000_000);
    let odd = PricePoint::new(PricedAsset::Issued("a\\'b".to_owned()), 1_762_000_000);
    let price = UsdPrice {
        usd: "3875.9771086950777".parse().unwrap(),
        at: 1_761_999_979,
        confidence_bps: Some(9_900),
        source: "defillama".to_owned(),
    };
    let rows = [
        (
            priced.clone(),
            StoredPrice {
                price: Some(price.clone()),
                checked_at: 5,
            },
        ),
        (
            odd.clone(),
            StoredPrice {
                price: None,
                checked_at: 7,
            },
        ),
    ];
    store.remember_prices(1, &rows).await.unwrap();

    let read: HashMap<PricePoint, StoredPrice> = store
        .prices(1, &[priced.clone(), odd.clone()])
        .await
        .unwrap();
    assert_eq!(read[&priced].price, Some(price));
    assert!(read[&odd].price.is_none());
    assert_eq!(read[&odd].checked_at, 7);
    assert!(store.prices(10, &[priced]).await.unwrap().is_empty());

    let rate = FxRate {
        day: DECEMBER_20_2026,
        per_usd: "0.79".parse().unwrap(),
        published: DECEMBER_20_2026 - 2,
        source: "ecb".to_owned(),
    };
    let francs = "CHF".parse().unwrap();
    store
        .remember_rates(francs, std::slice::from_ref(&rate))
        .await
        .unwrap();
    assert_eq!(
        store.rates(francs, &[rate.day]).await.unwrap()[&rate.day],
        rate
    );
}

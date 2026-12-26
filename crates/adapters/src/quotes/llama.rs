use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io,
};

use application::eth::{PriceAnswer, PriceSource};
use domain::eth::{PricePoint, PricedAsset, UsdPrice};
use futures::StreamExt;
use reqwest::Client;
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::quotes::{fetch, fixed, market_of, nearest, token_text};

const SOURCE: &str = "defillama";
const URL: &str = "https://coins.llama.fi/batchHistorical";
const SEARCH_WIDTH: &str = "4h";
const REACH_SECS: u64 = 4 * 3_600;
const MAX_QUERY_CHARS: usize = 4_500;
const PARALLEL: usize = 4;

pub struct LlamaPrices {
    http_client: Client,
}

#[derive(Deserialize)]
struct Answer {
    coins: HashMap<String, Coin>,
}

#[derive(Deserialize)]
struct Coin {
    #[serde(default)]
    prices: Vec<Sample>,
}

#[derive(Deserialize)]
struct Sample {
    timestamp: u64,
    price: Box<RawValue>,
    confidence: Option<Box<RawValue>>,
}

impl LlamaPrices {
    pub fn new(http_client: Client) -> Self {
        Self { http_client }
    }

    async fn ask(&self, batch: &Batch) -> Result<HashMap<PricePoint, UsdPrice>, io::Error> {
        let coins = serde_json::to_string(&batch.coins)?;
        let request = self
            .http_client
            .get(URL)
            .query(&[("coins", coins.as_str()), ("searchWidth", SEARCH_WIDTH)]);
        match fetch(request).await? {
            Some(text) => read(&text, &batch.points),
            None => Ok(HashMap::new()),
        }
    }
}

fn read(
    text: &str,
    points: &[(String, PricePoint)],
) -> Result<HashMap<PricePoint, UsdPrice>, io::Error> {
    let answer: Answer = serde_json::from_str(text)?;
    let coins: HashMap<String, Vec<(u64, UsdPrice)>> = answer
        .coins
        .into_iter()
        .map(|(key, coin)| {
            let prices = coin.prices.iter().filter_map(price_of).collect();
            (key.to_lowercase(), prices)
        })
        .collect();

    Ok(points
        .iter()
        .filter_map(|(key, point)| {
            let prices = coins.get(&key.to_lowercase())?;
            let (_, price) = nearest(prices.iter(), point, REACH_SECS)?;
            Some((point.clone(), price.clone()))
        })
        .collect())
}

fn price_of(sample: &Sample) -> Option<(u64, UsdPrice)> {
    let usd = fixed(&sample.price).filter(|usd| !usd.is_zero())?;
    Some((
        sample.timestamp,
        UsdPrice {
            usd,
            at: sample.timestamp,
            confidence_bps: sample
                .confidence
                .as_deref()
                .map(|raw| fixed(raw).map_or(0, |confidence| confidence.bps())),
            source: SOURCE.to_owned(),
        },
    ))
}

fn coin_key(chain_id: u64, asset: &PricedAsset) -> Option<String> {
    let market = market_of(chain_id)?;
    match asset {
        PricedAsset::Native => Some(format!("coingecko:{}", market.native)),
        PricedAsset::Token(_) => Some(format!("{}:{}", market.llama, token_text(chain_id, asset)?)),
        PricedAsset::Issued(_) => None,
    }
}

#[derive(Default)]
struct Batch {
    coins: BTreeMap<String, Vec<u64>>,
    points: Vec<(String, PricePoint)>,
    chars: usize,
}

fn batches(chain_id: u64, wanted: &[PricePoint]) -> Vec<Batch> {
    let mut keyed: Vec<(String, &PricePoint)> = wanted
        .iter()
        .filter_map(|point| Some((coin_key(chain_id, &point.asset)?, point)))
        .collect();
    keyed.sort();

    let mut batches = vec![Batch::default()];
    for (key, point) in keyed {
        let Some(batch) = batches.last_mut() else {
            break;
        };
        let cost = 13
            + if batch.coins.contains_key(&key) {
                0
            } else {
                key.len() + 16
            };
        let batch = if batch.chars + cost > MAX_QUERY_CHARS {
            batches.push(Batch::default());
            match batches.last_mut() {
                Some(batch) => batch,
                None => break,
            }
        } else {
            batch
        };
        batch.chars += cost;
        batch
            .coins
            .entry(key.clone())
            .or_default()
            .push(point.middle());
        batch.points.push((key, point.clone()));
    }
    batches.retain(|batch| !batch.points.is_empty());
    batches
}

#[async_trait::async_trait]
impl PriceSource for LlamaPrices {
    fn name(&self) -> &str {
        SOURCE
    }

    fn serves(&self, chain_id: u64) -> bool {
        market_of(chain_id).is_some()
    }

    async fn prices(&self, chain_id: u64, wanted: &[PricePoint]) -> PriceAnswer {
        let answers: Vec<_> = futures::stream::iter(batches(chain_id, wanted))
            .map(|batch| async move {
                let answer = self.ask(&batch).await;
                (batch, answer)
            })
            .buffer_unordered(PARALLEL)
            .collect()
            .await;

        let mut found = HashMap::new();
        let mut failed = HashSet::new();
        for (batch, answer) in answers {
            match answer {
                Ok(prices) => found.extend(prices),
                Err(error) => {
                    tracing::warn!(
                        "{SOURCE} left {} prices of chain {chain_id} unanswered: {error}",
                        batch.points.len()
                    );
                    failed.extend(batch.points.into_iter().map(|(_, point)| point));
                }
            }
        }
        PriceAnswer { found, failed }
    }
}

#[cfg(test)]
mod tests {
    use domain::eth::EthAddress;

    use super::*;

    const TRON: u64 = crate::eth::tron::TRON_MAINNET;
    const USDT: &str = "TR7NHqjeKQxGTCi8q8ZY4pL8otSzgjLj6t";

    fn point(asset: PricedAsset, at: u64) -> PricePoint {
        PricePoint::new(asset, at)
    }

    #[test]
    fn a_tron_token_is_asked_in_base58_and_read_back_exactly() {
        let token = PricedAsset::Token(EthAddress::parse_any(USDT).unwrap());
        let point = point(token, 1_762_000_000);
        let batches = batches(TRON, std::slice::from_ref(&point));
        let text = format!(
            r#"{{"coins":{{"tron:{USDT}":{{"symbol":"USDT","prices":[
                {{"timestamp":1761990000,"price":0.5,"confidence":0.99}},
                {{"timestamp":1761999986,"price":0.9996080155566088,"confidence":0.99}}]}}}}}}"#
        );

        let prices = read(&text, &batches[0].points).unwrap();

        assert_eq!(batches[0].points[0].0, format!("tron:{USDT}"));
        assert_eq!(prices[&point].usd.to_string(), "0.9996080155566088");
        assert_eq!(prices[&point].confidence_bps, Some(9_900));
        assert_eq!(prices[&point].at, 1_761_999_986);
    }

    #[test]
    fn hostile_answers_leave_no_price_and_no_panic() {
        let points = vec![(
            "coingecko:ethereum".to_owned(),
            point(PricedAsset::Native, 1_762_000_000),
        )];
        for price in ["-5", "0", "null", "\"abc\"", "1e400"] {
            let text = format!(
                r#"{{"coins":{{"coingecko:ethereum":{{"prices":[{{"timestamp":1762000000,"price":{price}}}]}}}}}}"#
            );
            assert!(read(&text, &points).unwrap().is_empty(), "{price}");
        }
        assert!(read("<html>", &points).is_err());
    }

    #[test]
    fn long_requests_are_split_and_lose_nothing() {
        let wanted: Vec<PricePoint> = (0..2_000)
            .map(|index| point(PricedAsset::Native, 1_762_000_000 + index * 300))
            .collect();

        let batches = batches(1, &wanted);

        assert!(batches.len() > 1);
        assert!(batches.iter().all(|batch| batch.chars <= MAX_QUERY_CHARS));
        assert_eq!(
            batches
                .iter()
                .map(|batch| batch.points.len())
                .sum::<usize>(),
            wanted.len()
        );
    }
}

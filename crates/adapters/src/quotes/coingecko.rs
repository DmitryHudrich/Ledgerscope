use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io,
    time::{SystemTime, UNIX_EPOCH},
};

use application::eth::{PriceAnswer, PriceSource};
use domain::eth::{DAY_SECS, PricePoint, PricedAsset, UsdPrice};
use reqwest::Client;
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::quotes::{fetch, fixed, market_of, nearest, token_text};

const SOURCE: &str = "coingecko";
const URL: &str = "https://api.coingecko.com/api/v3/coins";
const KEY_HEADER: &str = "x-cg-demo-api-key";
const HISTORY_SECS: u64 = 364 * DAY_SECS;
const REACH_SECS: u64 = 12 * 3_600;
const MAX_ASSETS: usize = 15;

pub struct CoinGeckoPrices {
    http_client: Client,
    key: String,
}

#[derive(Deserialize)]
struct Answer {
    prices: Vec<(u64, Box<RawValue>)>,
}

impl CoinGeckoPrices {
    pub fn new(http_client: Client, key: &str) -> Option<Self> {
        let key = key.trim();
        (!key.is_empty()).then(|| Self {
            http_client,
            key: key.to_owned(),
        })
    }

    async fn ask(&self, path: &str, from: u64, to: u64) -> Result<Vec<(u64, UsdPrice)>, io::Error> {
        let request = self
            .http_client
            .get(format!("{URL}/{path}/market_chart/range"))
            .header(KEY_HEADER, &self.key)
            .query(&[
                ("vs_currency", "usd".to_owned()),
                ("from", from.to_string()),
                ("to", to.to_string()),
            ]);
        match fetch(request).await? {
            Some(text) => read(&text),
            None => Ok(Vec::new()),
        }
    }
}

fn read(text: &str) -> Result<Vec<(u64, UsdPrice)>, io::Error> {
    let answer: Answer = serde_json::from_str(text)?;
    Ok(answer
        .prices
        .iter()
        .filter_map(|(millis, raw)| {
            let at = millis / 1_000;
            let usd = fixed(raw).filter(|usd| !usd.is_zero())?;
            Some((
                at,
                UsdPrice {
                    usd,
                    at,
                    confidence_bps: None,
                    source: SOURCE.to_owned(),
                },
            ))
        })
        .collect())
}

fn coin_path(chain_id: u64, asset: &PricedAsset) -> Option<String> {
    let market = market_of(chain_id)?;
    match asset {
        PricedAsset::Native => Some(market.native.to_owned()),
        PricedAsset::Token(_) => Some(format!(
            "{}/contract/{}",
            market.gecko,
            token_text(chain_id, asset)?
        )),
        PricedAsset::Issued(_) => None,
    }
}

#[async_trait::async_trait]
impl PriceSource for CoinGeckoPrices {
    fn name(&self) -> &str {
        SOURCE
    }

    fn serves(&self, chain_id: u64) -> bool {
        market_of(chain_id).is_some()
    }

    async fn prices(&self, chain_id: u64, wanted: &[PricePoint]) -> PriceAnswer {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        let oldest = now.saturating_sub(HISTORY_SECS);
        let mut by_path: BTreeMap<String, Vec<&PricePoint>> = BTreeMap::new();
        for point in wanted.iter().filter(|point| point.bucket > oldest) {
            if let Some(path) = coin_path(chain_id, &point.asset) {
                by_path.entry(path).or_default().push(point);
            }
        }

        let mut found = HashMap::new();
        let mut failed = HashSet::new();
        for (index, (path, points)) in by_path.into_iter().enumerate() {
            let buckets = || points.iter().map(|point| point.bucket);
            let (Some(first), Some(last)) = (buckets().min(), buckets().max()) else {
                continue;
            };
            let answer = if index < MAX_ASSETS {
                let from = first.saturating_sub(REACH_SECS).max(oldest);
                self.ask(&path, from, last.saturating_add(REACH_SECS)).await
            } else {
                Err(io::Error::other("left for the next request"))
            };
            match answer {
                Ok(prices) => found.extend(points.into_iter().filter_map(|point| {
                    let (_, price) = nearest(prices.iter(), point, REACH_SECS)?;
                    Some((point.clone(), price.clone()))
                })),
                Err(error) => {
                    tracing::warn!("{SOURCE} did not price {path}: {error}");
                    failed.extend(points.into_iter().cloned());
                }
            }
        }
        PriceAnswer { found, failed }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chart_is_read_in_seconds() {
        let prices =
            read(r#"{"prices":[[1782000000000,0.9989265990459126],[1782003600000,-1]]}"#).unwrap();

        assert_eq!(prices.len(), 1);
        assert_eq!(prices[0].0, 1_782_000_000);
        assert_eq!(prices[0].1.usd.to_string(), "0.9989265990459126");
    }

    #[test]
    fn without_a_key_there_is_no_source() {
        assert!(CoinGeckoPrices::new(Client::new(), " ").is_none());
    }
}

use std::time::Duration;

use domain::eth::EthAddress;
use reqwest::{StatusCode, Url, header::RETRY_AFTER};
use serde_json::Value;

use crate::eth::{
    online::{Answer, LabelFetcher},
    tron::TRON_MAINNET,
};

const SOURCE: &str = "tronscan";
const API: &str = "https://apilist.tronscanapi.com/";
const API_KEY_HEADER: &str = "TRON-PRO-API-KEY";
const BASIC_TAGS: &str = "1";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const DEFAULT_COOLDOWN: Duration = Duration::from_secs(30);
const LONGEST_COOLDOWN: Duration = Duration::from_secs(300);
const LONGEST_LABEL: usize = 120;
const TAG_FIELDS: [&str; 4] = ["publicTag", "blueTag", "greyTag", "redTag"];

pub fn serves(chain_id: u64) -> bool {
    chain_id == TRON_MAINNET
}

pub fn cooldown_of(response: &reqwest::Response) -> Duration {
    response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map(Duration::from_secs)
        .unwrap_or(DEFAULT_COOLDOWN)
        .min(LONGEST_COOLDOWN)
}

pub fn shorten(value: &str) -> String {
    value.trim().chars().take(LONGEST_LABEL).collect()
}

pub struct TronscanFetcher {
    client: reqwest::Client,
    base: Url,
    api_key: String,
}

impl TronscanFetcher {
    pub fn new(client: reqwest::Client, api_key: &str) -> Option<Self> {
        let api_key = api_key.trim();
        if api_key.is_empty() {
            return None;
        }
        Some(Self {
            client,
            base: Url::parse(API).ok()?,
            api_key: api_key.to_owned(),
        })
    }
}

#[async_trait::async_trait]
impl LabelFetcher for TronscanFetcher {
    fn name(&self) -> &str {
        SOURCE
    }

    async fn fetch(&self, address: &EthAddress) -> Answer {
        let Ok(mut url) = self.base.join("api/account/tag") else {
            return Answer::Failed;
        };
        url.query_pairs_mut()
            .append_pair("address", &address.tron_base58())
            .append_pair("type", BASIC_TAGS);

        let response = self
            .client
            .get(url)
            .header(API_KEY_HEADER, &self.api_key)
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await;
        let response = match response {
            Ok(response) => response,
            Err(error) => {
                tracing::debug!("tronscan did not answer: {}", error.without_url());
                return Answer::Failed;
            }
        };

        match response.status() {
            StatusCode::OK => {}
            StatusCode::TOO_MANY_REQUESTS => return Answer::Cooldown(cooldown_of(&response)),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Answer::Rejected,
            StatusCode::BAD_REQUEST => return Answer::Labels(Vec::new()),
            status => {
                tracing::debug!("tronscan answered {status}");
                return Answer::Failed;
            }
        }

        match response.json::<Value>().await {
            Ok(body) => Answer::Labels(tags(&body)),
            Err(_) => Answer::Failed,
        }
    }
}

fn tags(body: &Value) -> Vec<String> {
    let mut labels: Vec<String> = Vec::new();
    for field in TAG_FIELDS {
        let Some(value) = body.get(field).and_then(Value::as_str) else {
            continue;
        };
        let value = shorten(value);
        if !value.is_empty() && !labels.contains(&value) {
            labels.push(value);
        }
    }
    labels
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn every_filled_tag_becomes_one_label() {
        let body = json!({
            "blueTag": "JustLend",
            "greyTag": "Exchange",
            "redTag": "",
            "publicTag": "Binance Hot Wallet"
        });
        assert_eq!(
            tags(&body),
            vec!["Binance Hot Wallet", "JustLend", "Exchange"]
        );
    }

    #[test]
    fn an_unrecorded_address_has_no_labels() {
        assert!(tags(&json!({"blueTag": "", "greyTag": "", "redTag": ""})).is_empty());
        assert!(tags(&json!({})).is_empty());
        assert!(tags(&json!(null)).is_empty());
    }

    #[test]
    fn repeated_and_oversized_tags_are_trimmed() {
        let long = "x".repeat(500);
        let body = json!({"publicTag": "  Same ", "blueTag": "Same", "greyTag": long});
        let found = tags(&body);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0], "Same");
        assert_eq!(found[1].chars().count(), LONGEST_LABEL);
    }

    #[test]
    fn only_the_mainnet_has_labels() {
        assert!(serves(TRON_MAINNET));
        assert!(!serves(1));
    }
}

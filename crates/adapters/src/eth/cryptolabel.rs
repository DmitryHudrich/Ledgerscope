use std::time::Duration;

use domain::eth::EthAddress;
use reqwest::{StatusCode, Url};
use serde_json::Value;

use crate::eth::{
    online::{Answer, Found, LabelFetcher},
    tron::TRON_MAINNET,
    tronscan::{cooldown_of, shorten},
};

const SOURCE: &str = "cryptolabel";
const API: &str = "https://cryptolabel.io/api/v1/";
const API_KEY_HEADER: &str = "X-API-Key";
const USER_AGENT: &str = "ledgerscope";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

pub fn chain_slug(chain_id: u64) -> Option<&'static str> {
    match chain_id {
        1 => Some("ethereum"),
        TRON_MAINNET => Some("tron"),
        _ => None,
    }
}

pub struct CryptoLabelFetcher {
    client: reqwest::Client,
    base: Url,
    api_key: String,
    chain: &'static str,
    tron: bool,
}

impl CryptoLabelFetcher {
    pub fn new(client: reqwest::Client, api_key: &str, chain_id: u64) -> Option<Self> {
        let api_key = api_key.trim();
        if api_key.is_empty() {
            return None;
        }
        let chain = chain_slug(chain_id)?;
        Some(Self {
            client,
            base: Url::parse(API).ok()?,
            api_key: api_key.to_owned(),
            chain,
            tron: chain_id == TRON_MAINNET,
        })
    }

    fn url(&self, address: &EthAddress) -> Option<Url> {
        let text = if self.tron {
            address.tron_base58()
        } else {
            address.to_string()
        };
        let mut url = self.base.clone();
        url.path_segments_mut()
            .ok()?
            .pop_if_empty()
            .extend(["address", self.chain, &text]);
        Some(url)
    }
}

#[async_trait::async_trait]
impl LabelFetcher for CryptoLabelFetcher {
    fn name(&self) -> &str {
        SOURCE
    }

    async fn fetch(&self, address: &EthAddress) -> Answer {
        let Some(url) = self.url(address) else {
            return Answer::Failed;
        };

        let response = self
            .client
            .get(url)
            .header(API_KEY_HEADER, &self.api_key)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::ACCEPT, "application/json")
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await;
        let response = match response {
            Ok(response) => response,
            Err(error) => {
                tracing::debug!("cryptolabel did not answer: {}", error.without_url());
                return Answer::Failed;
            }
        };

        match response.status() {
            StatusCode::OK => {}
            StatusCode::TOO_MANY_REQUESTS => return Answer::Cooldown(cooldown_of(&response)),
            StatusCode::UNAUTHORIZED => return Answer::Rejected,
            StatusCode::BAD_REQUEST => return Answer::Labels(Found::default()),
            status => {
                tracing::debug!("cryptolabel answered {status}");
                return Answer::Failed;
            }
        }

        match response.json::<Value>().await {
            Ok(body) => Answer::Labels(labels(&body).into()),
            Err(_) => Answer::Failed,
        }
    }
}

fn labels(body: &Value) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut add = |value: &str| {
        let value = shorten(value);
        if !value.is_empty() && !value.eq_ignore_ascii_case("unknown") && !found.contains(&value) {
            found.push(value);
        }
    };

    if let Some(name) = body.pointer("/entity/name").and_then(Value::as_str) {
        add(name);
    }
    let listed = body.get("labels").and_then(Value::as_array);
    for label in listed.into_iter().flatten() {
        let status = label.get("status").and_then(Value::as_str);
        if status.is_some_and(|status| status != "active") {
            continue;
        }
        if label.get("type").and_then(Value::as_str) == Some("unknown") {
            continue;
        }
        let text = label
            .get("readableType")
            .and_then(Value::as_str)
            .or_else(|| label.get("type").and_then(Value::as_str));
        if let Some(text) = text {
            add(text);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_entity_and_every_active_label_are_kept() {
        let body = json!({
            "entity": {"name": "Kraken", "category": "exchange"},
            "labels": [
                {"type": "exchange_cold_wallet", "readableType": "Exchange Cold Wallet", "status": "active"},
                {"type": "scam", "readableType": "Scam", "status": "historical"},
                {"type": "unknown", "readableType": "Unknown", "status": "active"}
            ]
        });
        assert_eq!(labels(&body), vec!["Kraken", "Exchange Cold Wallet"]);
    }

    #[test]
    fn an_unknown_address_has_no_labels() {
        let body = json!({"entity": {"name": "Unknown", "category": "unknown"}, "labels": []});
        assert!(labels(&body).is_empty());
        assert!(labels(&json!({})).is_empty());
        assert!(labels(&json!(null)).is_empty());
    }

    #[test]
    fn only_ethereum_and_tron_are_served() {
        assert_eq!(chain_slug(1), Some("ethereum"));
        assert_eq!(chain_slug(TRON_MAINNET), Some("tron"));
        assert_eq!(chain_slug(56), None);
    }

    #[test]
    fn the_address_goes_into_the_path() {
        let fetcher = CryptoLabelFetcher::new(reqwest::Client::new(), "key", TRON_MAINNET)
            .expect("a key was given");
        let url = fetcher.url(&EthAddress::from([7; 20])).expect("a url");
        assert!(
            url.as_str()
                .starts_with("https://cryptolabel.io/api/v1/address/tron/T")
        );
    }
}

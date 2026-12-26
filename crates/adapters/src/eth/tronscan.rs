use std::time::Duration;

use domain::eth::EthAddress;
use reqwest::{StatusCode, Url, header::RETRY_AFTER};
use serde_json::Value;

use crate::eth::{
    online::{Answer, Found, LabelFetcher},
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
const NAME_FIELDS: [&str; 2] = ["publicTag", "greyTag"];
const PROJECT_FIELD: &str = "blueTag";
const WARNING_FIELD: &str = "redTag";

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

    fn requests(&self) -> usize {
        2
    }

    fn revision(&self) -> u32 {
        2
    }

    async fn fetch(&self, address: &EthAddress) -> Answer {
        let text = address.tron_base58();
        let account = self
            .ask(
                "api/account/tag",
                &[("address", &text), ("type", BASIC_TAGS)],
            )
            .await;
        let account = match account {
            Ok(body) => body,
            Err(answer) => return answer,
        };
        if !filled(&[&account], &NAME_FIELDS).is_empty() {
            return Answer::Labels(found(&[&account]));
        }
        match self.ask("api/contract", &[("contract", &text)]).await {
            Ok(body) => Answer::Labels(found(&[&account, contract_record(&body)])),
            Err(answer) => answer,
        }
    }
}

impl TronscanFetcher {
    async fn ask(&self, path: &str, query: &[(&str, &str)]) -> Result<Value, Answer> {
        let Ok(mut url) = self.base.join(path) else {
            return Err(Answer::Failed);
        };
        url.query_pairs_mut().extend_pairs(query);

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
                return Err(Answer::Failed);
            }
        };

        match response.status() {
            StatusCode::OK => {}
            StatusCode::TOO_MANY_REQUESTS => {
                return Err(Answer::Cooldown(cooldown_of(&response)));
            }
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err(Answer::Rejected),
            StatusCode::BAD_REQUEST => return Ok(Value::Null),
            status => {
                tracing::debug!("tronscan answered {status}");
                return Err(Answer::Failed);
            }
        }

        response.json::<Value>().await.map_err(|_| Answer::Failed)
    }
}

fn contract_record(body: &Value) -> &Value {
    body.get("data")
        .and_then(|data| data.get(0))
        .unwrap_or(&Value::Null)
}

fn filled(records: &[&Value], fields: &[&str]) -> Vec<String> {
    let mut values: Vec<String> = Vec::new();
    for field in fields {
        for record in records {
            let Some(value) = record.get(field).and_then(Value::as_str) else {
                continue;
            };
            let value = shorten(value);
            if !value.is_empty() && !values.contains(&value) {
                values.push(value);
            }
        }
    }
    values
}

fn found(records: &[&Value]) -> Found {
    let mut labels = filled(records, &NAME_FIELDS);
    if labels.is_empty() {
        labels = filled(records, &[PROJECT_FIELD]);
    }
    Found {
        labels,
        warnings: filled(records, &[WARNING_FIELD]),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn names(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn the_project_tag_is_left_out_next_to_a_name() {
        let body = json!({
            "blueTag": "JustLend",
            "greyTag": "Exchange",
            "redTag": "",
            "publicTag": "Binance Hot Wallet"
        });
        assert_eq!(
            found(&[&body]),
            names(&["Binance Hot Wallet", "Exchange"]).into()
        );
    }

    #[test]
    fn the_project_tag_names_an_address_without_a_better_one() {
        let body = json!({"blueTag": "SUN", "publicTag": ""});
        assert_eq!(found(&[&body]), names(&["SUN"]).into());
    }

    #[test]
    fn a_red_tag_is_a_warning_and_never_a_label() {
        let body = json!({"redTag": "Scam", "publicTag": "Binance Hot Wallet"});
        let both = found(&[&body]);
        assert_eq!(both.labels, names(&["Binance Hot Wallet"]));
        assert_eq!(both.warnings, names(&["Scam"]));

        let alone = found(&[&json!({"redTag": "Suspicious"})]);
        assert!(alone.labels.is_empty());
        assert_eq!(alone.warnings, names(&["Suspicious"]));
    }

    #[test]
    fn an_unrecorded_address_has_no_labels() {
        let empty = json!({"blueTag": "", "greyTag": "", "redTag": ""});
        assert_eq!(found(&[&empty]), Found::default());
        assert_eq!(found(&[&json!({})]), Found::default());
        assert_eq!(found(&[&json!(null)]), Found::default());
    }

    #[test]
    fn repeated_and_oversized_tags_are_trimmed() {
        let long = "x".repeat(500);
        let body = json!({"publicTag": "  Same ", "greyTag": long});
        let labels = found(&[&body, &json!({"publicTag": "Same"})]).labels;
        assert_eq!(labels.len(), 2);
        assert_eq!(labels[0], "Same");
        assert_eq!(labels[1].chars().count(), LONGEST_LABEL);
    }

    #[test]
    fn a_contract_name_joins_the_warning_of_its_account() {
        let account = json!({"blueTag": "SUN", "redTag": "Suspicious"});
        let contract = json!({"data": [{
            "name": "UniversalRouter",
            "publicTag": "SUN: SunSwap UniversalRouter",
            "blueTag": "SUN",
            "redTag": "Suspicious"
        }]});
        let both = found(&[&account, contract_record(&contract)]);
        assert_eq!(both.labels, names(&["SUN: SunSwap UniversalRouter"]));
        assert_eq!(both.warnings, names(&["Suspicious"]));
        assert!(contract_record(&json!({"data": []})).is_null());
        assert!(contract_record(&json!(null)).is_null());
    }

    #[test]
    fn only_the_mainnet_has_labels() {
        assert!(serves(TRON_MAINNET));
        assert!(!serves(1));
    }
}

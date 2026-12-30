use std::time::Duration;

use application::eth::ports::{
    AddressScreener, HistoryList, HistorySpan, ScreenedActivity, ScreenerError,
};
use domain::eth::{ActivityEvent, ActivityToken, BlockAnchor, EthAddress, estimate_block};
use futures::StreamExt;
use reqwest::{StatusCode, Url};
use serde_json::{Value, json};

use crate::eth::{
    screening::{
        Attempt, Listing, covered, history_of, refused, sides, token_amount, tx_hash, unreachable,
        with_retries,
    },
    tron::{
        AMOUNT_FIELDS, COUNTERPARTY_FIELDS, TRON_MAINNET, TRON_NILE, TRON_SHASTA, number, text,
    },
};

const NAME: &str = "TronGrid";
const BLOCK_TIME_MS: u64 = 3_000;
const PAGE_SIZE: usize = 200;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
pub const API_KEY_HEADER: &str = "TRON-PRO-API-KEY";
const MAX_PROBES: usize = 12;
const PROBES_IN_FLIGHT: usize = 4;
const PROBE_BUCKET_MS: u64 = 3_600_000;
const SUSPENSION_SLACK: Duration = Duration::from_secs(1);
const LONGEST_SUSPENSION: Duration = Duration::from_secs(30);
const RETRY_WAITS: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(6),
];

pub fn base_url(chain_id: u64) -> Option<Url> {
    let raw = match chain_id {
        TRON_MAINNET => "https://api.trongrid.io/",
        TRON_NILE => "https://nile.trongrid.io/",
        TRON_SHASTA => "https://api.shasta.trongrid.io/",
        _ => return None,
    };
    Url::parse(raw).ok()
}

#[derive(Clone)]
pub struct TronGridScreener {
    client: reqwest::Client,
    base: Url,
    api_key: Option<String>,
}

impl TronGridScreener {
    pub fn new(client: reqwest::Client, base: Url, api_key: Option<String>) -> Self {
        Self {
            client,
            base,
            api_key: api_key.filter(|key| !key.trim().is_empty()),
        }
    }

    fn url(&self, path: &str) -> Result<Url, ScreenerError> {
        self.base
            .join(path)
            .map_err(|error| ScreenerError::Upstream(format!("bad path {path}: {error}")))
    }

    pub async fn contract_events(
        &self,
        contract: &str,
        event: Option<&str>,
        since_ms: u64,
        until_ms: Option<u64>,
        limit: usize,
    ) -> Result<Vec<Value>, ScreenerError> {
        let url = self.url(&format!("v1/contracts/{contract}/events"))?;
        let mut query = vec![
            ("limit", limit.min(PAGE_SIZE).to_string()),
            ("only_confirmed", "true".to_owned()),
            ("order_by", "block_timestamp,asc".to_owned()),
            ("min_block_timestamp", since_ms.to_string()),
        ];
        if let Some(event) = event {
            query.push(("event_name", event.to_owned()));
        }
        if let Some(until) = until_ms {
            query.push(("max_block_timestamp", until.to_string()));
        }
        let body = self
            .send(|| self.client.get(url.clone()).query(&query))
            .await?;
        body["data"]
            .as_array()
            .cloned()
            .ok_or_else(|| ScreenerError::Upstream("answered without events".to_owned()))
    }

    async fn send(
        &self,
        build: impl Fn() -> reqwest::RequestBuilder,
    ) -> Result<Value, ScreenerError> {
        with_retries(&RETRY_WAITS, || self.attempt(build())).await
    }

    async fn attempt(&self, request: reqwest::RequestBuilder) -> Attempt {
        match self.fetch(request).await {
            Ok(body) => match refusal(&body) {
                Some(ScreenerError::RateLimited) => {
                    Attempt::Limited(suspension(&body).map(patience))
                }
                Some(error) => Attempt::Done(Err(error)),
                None => Attempt::Done(Ok(body)),
            },
            Err(Fetched::Limited(hint)) => Attempt::Limited(hint.map(patience)),
            Err(Fetched::Failed(error)) => Attempt::Done(Err(error)),
        }
    }

    async fn fetch(&self, request: reqwest::RequestBuilder) -> Result<Value, Fetched> {
        let request = match &self.api_key {
            Some(key) => request.header(API_KEY_HEADER, key),
            None => request,
        };
        let response = request
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|error| Fetched::Failed(unreachable(error)))?;

        match response.status() {
            StatusCode::TOO_MANY_REQUESTS | StatusCode::FORBIDDEN => {
                let body = response.json::<Value>().await.unwrap_or(Value::Null);
                return Err(Fetched::Limited(suspension(&body)));
            }
            status if !status.is_success() => {
                return Err(Fetched::Failed(ScreenerError::Upstream(format!(
                    "answered {status}"
                ))));
            }
            _ => {}
        }

        response
            .json()
            .await
            .map_err(|error| Fetched::Failed(unreachable(error)))
    }

    async fn pages(
        &self,
        path: &str,
        since_ms: Option<u64>,
        until_ms: Option<u64>,
        oldest_first: bool,
        max_events: usize,
    ) -> Result<Listing, ScreenerError> {
        let url = self.url(path)?;
        let mut items = Vec::new();
        let mut fingerprint: Option<String> = None;

        loop {
            let mut query: Vec<(&str, String)> = vec![
                ("limit", PAGE_SIZE.to_string()),
                ("only_confirmed", "true".to_owned()),
                (
                    "order_by",
                    if oldest_first {
                        "block_timestamp,asc"
                    } else {
                        "block_timestamp,desc"
                    }
                    .to_owned(),
                ),
            ];
            if let Some(since) = since_ms {
                query.push(("min_timestamp", since.to_string()));
            }
            if let Some(until) = until_ms {
                query.push(("max_timestamp", until.to_string()));
            }
            if let Some(next) = &fingerprint {
                query.push(("fingerprint", next.clone()));
            }

            let body = self
                .send(|| self.client.get(url.clone()).query(&query))
                .await?;
            let page = body["data"].as_array().cloned().unwrap_or_default();
            let full = page.len() >= PAGE_SIZE;
            items.extend(page);

            fingerprint = body["meta"]["fingerprint"]
                .as_str()
                .filter(|next| !next.is_empty())
                .map(str::to_owned);

            match &fingerprint {
                Some(_) if full && items.len() < max_events => continue,
                Some(_) if full => {
                    return Ok(Listing::cut(items, |item| item["block_timestamp"].as_u64()));
                }
                _ => return Ok(Listing::whole(items)),
            }
        }
    }

    async fn head(&self) -> Result<BlockAnchor, ScreenerError> {
        let url = self.url("wallet/getnowblock")?;
        let body = self
            .send(|| self.client.post(url.clone()).json(&json!({})))
            .await?;
        anchor(&body)
    }

    async fn header(&self, number: u64) -> Result<BlockAnchor, ScreenerError> {
        let url = self.url("wallet/getblock")?;
        let payload = json!({ "id_or_num": number.to_string(), "detail": false });
        let body = self
            .send(|| self.client.post(url.clone()).json(&payload))
            .await?;
        anchor(&body)
    }

    async fn calibrate(
        &self,
        events: &[ActivityEvent],
        known: Vec<BlockAnchor>,
    ) -> Vec<BlockAnchor> {
        let mut stamps: Vec<u64> = events
            .iter()
            .filter(|event| event.block.is_none())
            .map(|event| event.timestamp_ms)
            .collect();
        stamps.sort_unstable();
        stamps.dedup_by_key(|stamp| *stamp / PROBE_BUCKET_MS);

        let picked: Vec<u64> = match stamps.len() {
            0 => Vec::new(),
            count if count <= MAX_PROBES => stamps,
            count => (0..MAX_PROBES)
                .filter_map(|step| stamps.get(step * (count - 1) / (MAX_PROBES - 1)).copied())
                .collect(),
        };
        let probes: Vec<u64> = picked
            .into_iter()
            .filter_map(|stamp| estimate_block(&known, stamp, BLOCK_TIME_MS))
            .collect();

        let found: Vec<BlockAnchor> = futures::stream::iter(probes)
            .map(|number| self.header(number))
            .buffer_unordered(PROBES_IN_FLIGHT)
            .filter_map(|probed| async move {
                match probed {
                    Ok(anchor) => Some(anchor),
                    Err(error) => {
                        tracing::debug!("trongrid block probe failed: {error}");
                        None
                    }
                }
            })
            .collect()
            .await;

        known.into_iter().chain(found).collect()
    }
}

enum Fetched {
    Limited(Option<Duration>),
    Failed(ScreenerError),
}

fn patience(hint: Duration) -> Duration {
    (hint + SUSPENSION_SLACK).min(LONGEST_SUSPENSION)
}

fn suspension(body: &Value) -> Option<Duration> {
    let message = body["Error"].as_str().or_else(|| body["error"].as_str())?;
    let lowered = message.to_ascii_lowercase();
    let tail = &lowered[lowered.find("suspended for")? + "suspended for".len()..];
    let digits: String = tail
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse::<u64>().ok().map(Duration::from_secs)
}

fn refusal(body: &Value) -> Option<ScreenerError> {
    let message = body["Error"].as_str().or_else(|| {
        (body["success"].as_bool() == Some(false))
            .then(|| body["error"].as_str().unwrap_or("no reason given"))
    })?;
    let lowered = message.to_ascii_lowercase();
    if lowered.contains("rate") || lowered.contains("suspended") || lowered.contains("limit") {
        return Some(ScreenerError::RateLimited);
    }
    Some(refused(message))
}

fn anchor(body: &Value) -> Result<BlockAnchor, ScreenerError> {
    let header = &body["block_header"]["raw_data"];
    match (header["number"].as_u64(), header["timestamp"].as_u64()) {
        (Some(block), Some(timestamp_ms)) => Ok(BlockAnchor {
            block,
            timestamp_ms,
        }),
        _ => Err(ScreenerError::Upstream(
            "the node named no block".to_owned(),
        )),
    }
}

#[async_trait::async_trait]
impl AddressScreener for TronGridScreener {
    fn name(&self) -> &str {
        NAME
    }

    fn block_time_ms(&self) -> u64 {
        BLOCK_TIME_MS
    }

    async fn activity(
        &self,
        address: &EthAddress,
        until_ms: Option<u64>,
        max_events: usize,
    ) -> Result<ScreenedActivity, ScreenerError> {
        let account = address.tron_base58();
        let native_path = format!("v1/accounts/{account}/transactions");
        let token_path = format!("v1/accounts/{account}/transactions/trc20");

        let (native, tokens, head) = futures::future::try_join3(
            self.pages(&native_path, None, until_ms, false, max_events),
            self.pages(&token_path, None, until_ms, false, max_events),
            self.head(),
        )
        .await?;

        let cutoff_ms = native.cutoff_ms.max(tokens.cutoff_ms);
        let found = native
            .items
            .iter()
            .filter_map(|item| native_event(item, address))
            .chain(
                tokens
                    .items
                    .iter()
                    .filter_map(|item| token_event(item, address)),
            );
        let events = covered(found, cutoff_ms);

        let known = std::iter::once(head)
            .chain(events.iter().filter_map(|event| {
                Some(BlockAnchor {
                    block: event.block?,
                    timestamp_ms: event.timestamp_ms,
                })
            }))
            .collect();
        let anchors = self.calibrate(&events, known).await;

        Ok(ScreenedActivity {
            events,
            anchors,
            cutoff_ms,
        })
    }

    async fn history(
        &self,
        address: &EthAddress,
        span: HistorySpan,
        max_txs: usize,
    ) -> Result<HistoryList, ScreenerError> {
        let account = address.tron_base58();
        let native_path = format!("v1/accounts/{account}/transactions");
        let token_path = format!("v1/accounts/{account}/transactions/trc20");
        let since = Some(span.from_time.saturating_mul(1_000));
        let until = Some(span.to_time.saturating_mul(1_000).saturating_add(999));
        let (native, tokens) = futures::future::try_join(
            self.pages(&native_path, since, until, span.oldest_first, max_txs),
            self.pages(&token_path, since, until, span.oldest_first, max_txs),
        )
        .await?;
        Ok(history_of(
            &[native, tokens],
            span,
            |item| {
                ["txID", "transaction_id", "tx_id"]
                    .iter()
                    .find_map(|field| tx_hash(&item[*field]))
            },
            |item| item["block_timestamp"].as_u64(),
        ))
    }
}

fn native_event(item: &Value, me: &EthAddress) -> Option<ActivityEvent> {
    if item.get("internal_tx_id").is_some() {
        return internal_event(item, me);
    }

    let contract = &item["raw_data"]["contract"][0];
    let kind = contract["type"].as_str()?;
    let value = &contract["parameter"]["value"];
    let owner = address(&value["owner_address"])?;
    let target = COUNTERPARTY_FIELDS
        .iter()
        .find_map(|field| address(&value[*field]));
    let (direction, counterparty) = sides(me, Some(owner), target);

    let (amount, token) = match kind {
        "TriggerSmartContract" => (number(&value["call_value"]), None),
        "TransferAssetContract" => {
            let id = text(&value["asset_name"])
                .or_else(|| value["asset_name"].as_str().map(str::to_owned))?;
            (
                number(&value["amount"]),
                Some(ActivityToken {
                    contract: None,
                    symbol: id,
                    decimals: 0,
                }),
            )
        }
        _ => (
            AMOUNT_FIELDS
                .iter()
                .map(|field| number(&value[*field]))
                .find(|amount| !amount.is_zero())
                .unwrap_or_default(),
            None,
        ),
    };

    Some(ActivityEvent {
        tx_hash: tx_hash(&item["txID"])?,
        block: item["blockNumber"].as_u64(),
        timestamp_ms: item["block_timestamp"].as_u64()?,
        direction,
        counterparty,
        amount,
        token,
        action: kind.trim_end_matches("Contract").to_owned(),
    })
}

fn internal_event(item: &Value, me: &EthAddress) -> Option<ActivityEvent> {
    let amount = number(&item["data"]["call_value"]["_"]);
    if amount.is_zero() {
        return None;
    }
    let from = address(&item["from_address"]);
    let to = address(&item["to_address"]);
    let (direction, counterparty) = sides(me, from, to);

    Some(ActivityEvent {
        tx_hash: tx_hash(&item["tx_id"])?,
        block: None,
        timestamp_ms: item["block_timestamp"].as_u64()?,
        direction,
        counterparty,
        amount,
        token: None,
        action: "Internal".to_owned(),
    })
}

fn token_event(item: &Value, me: &EthAddress) -> Option<ActivityEvent> {
    let from = address(&item["from"]);
    let to = address(&item["to"]);
    let (direction, counterparty) = sides(me, from, to);
    let info = &item["token_info"];

    Some(ActivityEvent {
        tx_hash: tx_hash(&item["transaction_id"])?,
        block: None,
        timestamp_ms: item["block_timestamp"].as_u64()?,
        direction,
        counterparty,
        amount: token_amount(&item["value"]),
        token: Some(ActivityToken {
            contract: address(&info["address"]),
            symbol: info["symbol"]
                .as_str()
                .map(|symbol| symbol.chars().take(32).collect())
                .unwrap_or_else(|| "TRC20".to_owned()),
            decimals: info["decimals"]
                .as_u64()
                .and_then(|decimals| u8::try_from(decimals).ok())
                .unwrap_or_default(),
        }),
        action: item["type"].as_str().unwrap_or("Transfer").to_owned(),
    })
}

fn address(value: &Value) -> Option<EthAddress> {
    EthAddress::parse_any(value.as_str()?).ok()
}

#[cfg(test)]
mod tests {
    use alloy_primitives::U256;
    use domain::eth::ActivityDirection;

    use super::*;

    const ME: &str = "TR7NHqjeKQxGTCi8q8ZY4pL8otSzgjLj6t";

    fn me() -> EthAddress {
        EthAddress::from_tron_base58(ME).unwrap()
    }

    #[test]
    fn a_trx_transfer_out_keeps_its_block() {
        let item = json!({
            "txID": "9f448fef95d362d2b0e8c4d79b1b51a59bda01c70d478a3d1e1cf8b1f5251244",
            "blockNumber": 70_000_000u64,
            "block_timestamp": 1_740_000_000_000u64,
            "raw_data": {"contract": [{
                "type": "TransferContract",
                "parameter": {"value": {
                    "owner_address": me().tron_hex(),
                    "to_address": "41c686c48436aec3a1dfce4ac5a4526c39366985ba",
                    "amount": 1_500_000u64
                }}
            }]}
        });

        let event = native_event(&item, &me()).unwrap();

        assert_eq!(event.block, Some(70_000_000));
        assert_eq!(event.direction, ActivityDirection::Out);
        assert_eq!(event.amount, U256::from(1_500_000u64));
        assert_eq!(event.action, "Transfer");
    }

    #[test]
    fn a_trc20_transfer_in_names_its_token() {
        let item = json!({
            "transaction_id": "9f448fef95d362d2b0e8c4d79b1b51a59bda01c70d478a3d1e1cf8b1f5251244",
            "block_timestamp": 1_740_000_000_000u64,
            "from": "TUEZSdKsoDHQMeZwihtdoBiN46zxhGWYdH",
            "to": ME,
            "type": "Transfer",
            "value": "250000000",
            "token_info": {"symbol": "USDT", "address": ME, "decimals": 6}
        });

        let event = token_event(&item, &me()).unwrap();

        assert_eq!(event.direction, ActivityDirection::In);
        assert_eq!(event.block, None);
        assert_eq!(event.token.unwrap().decimals, 6);
    }

    #[test]
    fn junk_is_skipped_not_fatal() {
        assert!(native_event(&json!({"txID": 5}), &me()).is_none());
        assert!(token_event(&json!({"value": "x"}), &me()).is_none());
        assert!(internal_event(&json!({"internal_tx_id": "a"}), &me()).is_none());
    }

    #[test]
    fn the_suspension_is_read_from_the_refusal() {
        let body = json!({"Error": "The user exceeds the frequency limit(500), and the query server is suspended for 8 s"});
        assert_eq!(super::suspension(&body), Some(Duration::from_secs(8)));
        assert_eq!(super::suspension(&json!({"Error": "rate limit"})), None);
        assert_eq!(super::suspension(&Value::Null), None);
    }

    #[test]
    fn a_credit_refusal_reads_as_rate_limiting() {
        let body = json!({"Error": "request credit rate exceeded the allowed_credit(300 credits/s), and the query server is suspended for 5 s."});

        assert!(matches!(refusal(&body), Some(ScreenerError::RateLimited)));
        assert!(refusal(&json!({"data": [], "success": true})).is_none());
        assert!(matches!(
            refusal(&json!({"success": false, "error": "bad address"})),
            Some(ScreenerError::Upstream(_))
        ));
    }

    #[test]
    fn only_tron_networks_have_a_screener() {
        assert!(base_url(TRON_MAINNET).is_some());
        assert!(base_url(1).is_none());
    }
}

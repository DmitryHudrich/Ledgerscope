use std::{str::FromStr, time::Duration};

use alloy_primitives::{TxHash, U256};
use application::eth::ports::{AddressScreener, ScreenedActivity, ScreenerError};
use domain::eth::{ActivityDirection, ActivityEvent, ActivityToken, EthAddress};
use reqwest::Url;
use serde_json::Value;

const NAME: &str = "Etherscan";
const API: &str = "https://api.etherscan.io/v2/api";
const PAGE_SIZE: usize = 1_000;
const WINDOW_LIMIT: usize = 10_000;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const RETRY_WAITS: [Duration; 4] = [
    Duration::from_millis(600),
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
];
const FALLBACK_BLOCK_TIME_MS: u64 = 12_000;

const CHAINS: &[(u64, u64)] = &[
    (1, 12_000),
    (10, 2_000),
    (56, 750),
    (100, 5_000),
    (137, 2_000),
    (146, 1_000),
    (204, 1_000),
    (252, 2_000),
    (324, 1_000),
    (480, 2_000),
    (1101, 3_000),
    (1284, 6_000),
    (5000, 2_000),
    (8453, 2_000),
    (42161, 250),
    (42170, 250),
    (43114, 2_000),
    (59144, 2_000),
    (81457, 2_000),
    (130, 1_000),
    (167000, 12_000),
    (534352, 3_000),
    (17000, 12_000),
    (560048, 12_000),
    (11155111, 12_000),
    (84532, 2_000),
    (421614, 250),
    (11155420, 2_000),
    (80002, 2_000),
];

pub fn serves(chain_id: u64) -> bool {
    CHAINS.iter().any(|(served, _)| *served == chain_id)
}

pub struct EtherscanScreener {
    client: reqwest::Client,
    chain_id: u64,
    api_key: String,
}

impl EtherscanScreener {
    pub fn new(client: reqwest::Client, chain_id: u64, api_key: String) -> Option<Self> {
        let api_key = api_key.trim().to_owned();
        (serves(chain_id) && !api_key.is_empty()).then_some(Self {
            client,
            chain_id,
            api_key,
        })
    }

    async fn call(&self, params: &[(&str, String)]) -> Result<Value, ScreenerError> {
        let mut waits = RETRY_WAITS.iter();
        loop {
            match self.attempt(params).await {
                Err(ScreenerError::RateLimited) => match waits.next() {
                    Some(wait) => tokio::time::sleep(*wait).await,
                    None => return Err(ScreenerError::RateLimited),
                },
                done => return done,
            }
        }
    }

    async fn attempt(&self, params: &[(&str, String)]) -> Result<Value, ScreenerError> {
        let url = Url::parse(API).map_err(|error| ScreenerError::Upstream(error.to_string()))?;
        let response = self
            .client
            .get(url)
            .query(&[("chainid", self.chain_id.to_string())])
            .query(params)
            .query(&[("apikey", self.api_key.as_str())])
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|error| ScreenerError::Upstream(error.without_url().to_string()))?;

        let status = response.status();
        if status.as_u16() == 429 {
            return Err(ScreenerError::RateLimited);
        }
        if !status.is_success() {
            return Err(ScreenerError::Upstream(format!("answered {status}")));
        }
        let body: Value = response
            .json()
            .await
            .map_err(|error| ScreenerError::Upstream(error.without_url().to_string()))?;
        verdict(body)
    }

    async fn listing(
        &self,
        action: &str,
        address: &EthAddress,
        end_block: Option<u64>,
        max_events: usize,
    ) -> Result<Listing, ScreenerError> {
        let budget = max_events.min(WINDOW_LIMIT);
        let offset = PAGE_SIZE.min(budget).max(1);
        let mut items = Vec::new();
        let mut page = 1usize;

        loop {
            let mut params = vec![
                ("module", "account".to_owned()),
                ("action", action.to_owned()),
                ("address", address.to_string()),
                ("startblock", "0".to_owned()),
                ("page", page.to_string()),
                ("offset", offset.to_string()),
                ("sort", "desc".to_owned()),
            ];
            if let Some(end) = end_block {
                params.push(("endblock", end.to_string()));
            }

            let body = self.call(&params).await?;
            let batch = body["result"].as_array().cloned().unwrap_or_default();
            let full = batch.len() >= offset;
            items.extend(batch);

            if !full {
                return Ok(Listing {
                    items,
                    cutoff_ms: None,
                });
            }
            if items.len() >= budget || (page + 1) * offset > WINDOW_LIMIT {
                let oldest = items
                    .iter()
                    .filter_map(|item| whole(&item["timeStamp"]))
                    .min()
                    .map(|stamp| stamp.saturating_mul(1000));
                return Ok(Listing {
                    items,
                    cutoff_ms: oldest,
                });
            }
            page += 1;
        }
    }

    async fn block_before(&self, until_ms: u64) -> Result<u64, ScreenerError> {
        let body = self
            .call(&[
                ("module", "block".to_owned()),
                ("action", "getblocknobytime".to_owned()),
                ("timestamp", (until_ms / 1000).to_string()),
                ("closest", "before".to_owned()),
            ])
            .await?;
        whole(&body["result"])
            .ok_or_else(|| ScreenerError::Upstream("no block for that time".to_owned()))
    }
}

struct Listing {
    items: Vec<Value>,
    cutoff_ms: Option<u64>,
}

#[async_trait::async_trait]
impl AddressScreener for EtherscanScreener {
    fn name(&self) -> &str {
        NAME
    }

    fn block_time_ms(&self) -> u64 {
        CHAINS
            .iter()
            .find(|(chain, _)| *chain == self.chain_id)
            .map_or(FALLBACK_BLOCK_TIME_MS, |(_, block_time)| *block_time)
    }

    async fn activity(
        &self,
        address: &EthAddress,
        until_ms: Option<u64>,
        max_events: usize,
    ) -> Result<ScreenedActivity, ScreenerError> {
        let end_block = match until_ms {
            Some(until) => Some(self.block_before(until).await?),
            None => None,
        };

        let native = self
            .listing("txlist", address, end_block, max_events)
            .await?;
        let internal = self
            .listing("txlistinternal", address, end_block, max_events)
            .await?;
        let tokens = self
            .listing("tokentx", address, end_block, max_events)
            .await?;

        let cutoff_ms = native
            .cutoff_ms
            .max(internal.cutoff_ms)
            .max(tokens.cutoff_ms);
        let events = native
            .items
            .iter()
            .filter_map(|item| plain_event(item, address, "Transfer"))
            .chain(
                internal
                    .items
                    .iter()
                    .filter_map(|item| plain_event(item, address, "Internal"))
                    .filter(|event| !event.amount.is_zero()),
            )
            .chain(
                tokens
                    .items
                    .iter()
                    .filter_map(|item| token_event(item, address)),
            )
            .filter(|event| cutoff_ms.is_none_or(|cutoff| event.timestamp_ms >= cutoff))
            .collect();

        Ok(ScreenedActivity {
            events,
            anchors: Vec::new(),
            cutoff_ms,
        })
    }
}

fn verdict(body: Value) -> Result<Value, ScreenerError> {
    if body["status"].as_str() != Some("0") {
        return Ok(body);
    }
    let message = body["message"].as_str().unwrap_or_default();
    let detail = body["result"].as_str().unwrap_or(message);
    if message.eq_ignore_ascii_case("No transactions found")
        || detail.eq_ignore_ascii_case("No transactions found")
        || body["result"].as_array().is_some_and(Vec::is_empty)
    {
        return Ok(body);
    }
    if detail.to_ascii_lowercase().contains("rate limit") {
        return Err(ScreenerError::RateLimited);
    }
    Err(ScreenerError::Upstream(detail.chars().take(200).collect()))
}

fn whole(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|raw| raw.parse().ok()))
}

fn base_event(
    item: &Value,
    me: &EthAddress,
) -> Option<(TxHash, u64, u64, ActivityDirection, Option<EthAddress>)> {
    let from = address(&item["from"]);
    let to = address(&item["to"]).or_else(|| address(&item["contractAddress"]));
    let direction = match (from.as_ref() == Some(me), to.as_ref() == Some(me)) {
        (true, true) => ActivityDirection::Within,
        (true, false) => ActivityDirection::Out,
        _ => ActivityDirection::In,
    };
    let counterparty = if direction == ActivityDirection::Out {
        to
    } else {
        from
    };
    Some((
        TxHash::from_str(item["hash"].as_str()?).ok()?,
        whole(&item["blockNumber"])?,
        whole(&item["timeStamp"])?.saturating_mul(1000),
        direction,
        counterparty,
    ))
}

fn plain_event(item: &Value, me: &EthAddress, action: &str) -> Option<ActivityEvent> {
    if item["isError"].as_str() == Some("1") {
        return None;
    }
    let (tx_hash, block, timestamp_ms, direction, counterparty) = base_event(item, me)?;
    let call = item["functionName"]
        .as_str()
        .and_then(|name| name.split('(').next())
        .filter(|name| !name.is_empty());
    Some(ActivityEvent {
        tx_hash,
        block: Some(block),
        timestamp_ms,
        direction,
        counterparty,
        amount: amount(&item["value"]),
        token: None,
        action: call.unwrap_or(action).chars().take(48).collect(),
    })
}

fn token_event(item: &Value, me: &EthAddress) -> Option<ActivityEvent> {
    let from = address(&item["from"]);
    let to = address(&item["to"]);
    let direction = match (from.as_ref() == Some(me), to.as_ref() == Some(me)) {
        (true, true) => ActivityDirection::Within,
        (true, false) => ActivityDirection::Out,
        _ => ActivityDirection::In,
    };
    Some(ActivityEvent {
        tx_hash: TxHash::from_str(item["hash"].as_str()?).ok()?,
        block: Some(whole(&item["blockNumber"])?),
        timestamp_ms: whole(&item["timeStamp"])?.saturating_mul(1000),
        direction,
        counterparty: if direction == ActivityDirection::Out {
            to
        } else {
            from
        },
        amount: amount(&item["value"]),
        token: Some(ActivityToken {
            contract: address(&item["contractAddress"]),
            symbol: item["tokenSymbol"]
                .as_str()
                .filter(|symbol| !symbol.trim().is_empty())
                .map_or_else(
                    || "ERC20".to_owned(),
                    |symbol| symbol.chars().take(32).collect(),
                ),
            decimals: item["tokenDecimal"]
                .as_str()
                .and_then(|raw| raw.parse::<u8>().ok())
                .unwrap_or_default(),
        }),
        action: "Transfer".to_owned(),
    })
}

fn amount(value: &Value) -> U256 {
    value
        .as_str()
        .and_then(|raw| U256::from_str(raw).ok())
        .unwrap_or_default()
}

fn address(value: &Value) -> Option<EthAddress> {
    value
        .as_str()
        .filter(|raw| !raw.is_empty())
        .and_then(|raw| raw.parse().ok())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const ME: &str = "0x1111111111111111111111111111111111111111";

    fn me() -> EthAddress {
        ME.parse().unwrap()
    }

    #[test]
    fn a_native_transfer_out_keeps_its_block() {
        let item = json!({
            "blockNumber": "21000000",
            "timeStamp": "1730000000",
            "hash": "0x9f448fef95d362d2b0e8c4d79b1b51a59bda01c70d478a3d1e1cf8b1f5251244",
            "from": ME,
            "to": "0x2222222222222222222222222222222222222222",
            "value": "1500000000000000000",
            "isError": "0",
            "functionName": ""
        });

        let event = plain_event(&item, &me(), "Transfer").unwrap();

        assert_eq!(event.block, Some(21_000_000));
        assert_eq!(event.direction, ActivityDirection::Out);
        assert_eq!(event.timestamp_ms, 1_730_000_000_000);
        assert_eq!(event.action, "Transfer");
    }

    #[test]
    fn a_failed_tx_is_no_activity() {
        let item = json!({"blockNumber": "1", "timeStamp": "1", "hash": "0x00", "isError": "1"});
        assert!(plain_event(&item, &me(), "Transfer").is_none());
    }

    #[test]
    fn a_token_transfer_in_names_its_token() {
        let item = json!({
            "blockNumber": "21000001",
            "timeStamp": "1730000012",
            "hash": "0x9f448fef95d362d2b0e8c4d79b1b51a59bda01c70d478a3d1e1cf8b1f5251244",
            "from": "0x2222222222222222222222222222222222222222",
            "to": ME,
            "value": "250000000",
            "contractAddress": "0xdac17f958d2ee523a2206206994597c13d831ec7",
            "tokenSymbol": "USDT",
            "tokenDecimal": "6"
        });

        let event = token_event(&item, &me()).unwrap();

        assert_eq!(event.direction, ActivityDirection::In);
        assert_eq!(event.token.unwrap().decimals, 6);
    }

    #[test]
    fn empty_and_refused_answers_are_told_apart() {
        assert!(
            verdict(json!({"status": "0", "message": "No transactions found", "result": []}))
                .is_ok()
        );
        assert!(matches!(
            verdict(
                json!({"status": "0", "message": "NOTOK", "result": "Max calls per sec rate limit reached (3/sec)"})
            ),
            Err(ScreenerError::RateLimited)
        ));
        assert!(matches!(
            verdict(json!({"status": "0", "message": "NOTOK", "result": "Invalid API Key"})),
            Err(ScreenerError::Upstream(_))
        ));
    }
}

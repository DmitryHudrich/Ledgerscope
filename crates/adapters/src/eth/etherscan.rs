use std::{io, sync::Arc, time::Duration};

use alloy_primitives::{TxHash, U256};
use application::eth::ports::{
    AddressScreener, FoundMoves, HistoryList, HistorySpan, NativeMoveSource, ScreenedActivity,
    ScreenerError,
};
use domain::eth::{ActivityEvent, ActivityToken, EthAddress, NativeMove, SourceKind, TagSource};
use reqwest::Url;
use serde_json::Value;

use crate::eth::{
    rate_limiter::RateLimiter,
    screening::{
        Attempt, Listing, covered, history_of, refused, sides, token_amount, tx_hash, unreachable,
        with_retries,
    },
};

const NAME: &str = "Etherscan";
const INNER_SOURCE: &str = "etherscan.txlistinternal";
const API: &str = "https://api.etherscan.io/v2/api";
const PAGE_SIZE: usize = 1_000;
const WINDOW_LIMIT: usize = 10_000;
const HISTORY_LISTS: [&str; 3] = ["txlist", "txlistinternal", "tokentx"];
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const RETRY_WAITS: [Duration; 4] = [
    Duration::from_millis(600),
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
];
const FALLBACK_BLOCK_TIME_MS: u64 = 12_000;
const PAID_CHAIN_REFUSAL: &str = "free api access is not supported for this chain";
const PAID_CHAIN: &str = "this network is available only on a paid Etherscan plan";
const DELEGATED_CALLS: [&str; 3] = ["delegatecall", "callcode", "staticcall"];

const CHAINS: &[(u64, u64)] = &[
    (1, 12_000),
    (10, 2_000),
    (56, 750),
    (100, 5_000),
    (137, 2_000),
    (146, 1_000),
    (252, 2_000),
    (480, 2_000),
    (5000, 2_000),
    (8453, 2_000),
    (42161, 250),
    (43114, 2_000),
    (59144, 2_000),
    (130, 1_000),
    (167000, 12_000),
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

#[derive(Clone)]
pub struct EtherscanKey {
    secret: String,
    limiter: Arc<RateLimiter>,
}

impl EtherscanKey {
    pub fn new(secret: &str, rps: u32) -> Option<Self> {
        let secret = secret.trim();
        (!secret.is_empty()).then(|| Self {
            secret: secret.to_owned(),
            limiter: Arc::new(RateLimiter::new(rps)),
        })
    }
}

pub struct EtherscanScreener {
    client: reqwest::Client,
    chain_id: u64,
    key: EtherscanKey,
}

impl EtherscanScreener {
    pub fn new(client: reqwest::Client, chain_id: u64, key: EtherscanKey) -> Option<Self> {
        serves(chain_id).then_some(Self {
            client,
            chain_id,
            key,
        })
    }

    async fn call(&self, params: &[(&str, String)]) -> Result<Value, ScreenerError> {
        with_retries(&RETRY_WAITS, || self.attempt(params)).await
    }

    async fn attempt(&self, params: &[(&str, String)]) -> Attempt {
        match self.fetch(params).await {
            Err(ScreenerError::RateLimited) => Attempt::Limited(None),
            done => Attempt::Done(done),
        }
    }

    async fn fetch(&self, params: &[(&str, String)]) -> Result<Value, ScreenerError> {
        let _turn = self.key.limiter.acquire(1).await;
        let url = Url::parse(API).map_err(|error| ScreenerError::Upstream(error.to_string()))?;
        let response = self
            .client
            .get(url)
            .query(&[("chainid", self.chain_id.to_string())])
            .query(params)
            .query(&[("apikey", self.key.secret.as_str())])
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(unreachable)?;

        let status = response.status();
        if status.as_u16() == 429 {
            return Err(ScreenerError::RateLimited);
        }
        if !status.is_success() {
            return Err(ScreenerError::Upstream(format!("answered {status}")));
        }
        let body: Value = response.json().await.map_err(unreachable)?;
        verdict(body)
    }

    async fn listing(
        &self,
        action: &str,
        address: &EthAddress,
        blocks: (u64, Option<u64>),
        oldest_first: bool,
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
                ("startblock", blocks.0.to_string()),
                ("page", page.to_string()),
                ("offset", offset.to_string()),
                ("sort", if oldest_first { "asc" } else { "desc" }.to_owned()),
            ];
            if let Some(end) = blocks.1 {
                params.push(("endblock", end.to_string()));
            }

            let body = self.call(&params).await?;
            let batch = body["result"].as_array().cloned().unwrap_or_default();
            let full = batch.len() >= offset;
            items.extend(batch);

            if !full {
                return Ok(Listing::whole(items));
            }
            if items.len() >= budget || (page + 1) * offset > WINDOW_LIMIT {
                return Ok(Listing::cut(items, |item| {
                    whole(&item["timeStamp"]).map(|stamp| stamp.saturating_mul(1000))
                }));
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

    async fn inner_moves(&self, tx_hash: &TxHash) -> Result<Vec<NativeMove>, ScreenerError> {
        let body = self
            .call(&[
                ("module", "account".to_owned()),
                ("action", "txlistinternal".to_owned()),
                ("txhash", tx_hash.to_string()),
            ])
            .await?;
        moves(&body)
    }
}

#[async_trait::async_trait]
impl NativeMoveSource for EtherscanScreener {
    fn source(&self) -> TagSource {
        TagSource::new(SourceKind::Provider, INNER_SOURCE, 1)
    }

    async fn moves(&self, tx: &TxHash, _block: u64) -> io::Result<Option<Vec<FoundMoves>>> {
        let moves = self.inner_moves(tx).await.map_err(io::Error::other)?;
        Ok(Some(vec![FoundMoves {
            tx: *tx,
            moves,
            exact: true,
        }]))
    }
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
            .listing("txlist", address, (0, end_block), false, max_events)
            .await?;
        let internal = self
            .listing("txlistinternal", address, (0, end_block), false, max_events)
            .await?;
        let tokens = self
            .listing("tokentx", address, (0, end_block), false, max_events)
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
            );

        Ok(ScreenedActivity {
            events: covered(events, cutoff_ms),
            anchors: Vec::new(),
            cutoff_ms,
        })
    }

    async fn history(
        &self,
        address: &EthAddress,
        span: HistorySpan,
        max_txs: usize,
    ) -> Result<HistoryList, ScreenerError> {
        let first = self
            .block_before(span.from_time.saturating_mul(1_000))
            .await?;
        let end = span.to_time.min(now()).saturating_mul(1_000);
        let last = self.block_before(end).await?;
        let blocks = (first, Some(last));
        let mut lists = Vec::with_capacity(HISTORY_LISTS.len());
        for action in HISTORY_LISTS {
            lists.push(
                self.listing(action, address, blocks, span.oldest_first, max_txs)
                    .await?,
            );
        }
        Ok(history_of(
            &lists,
            span,
            |item| tx_hash(&item["hash"]),
            |item| whole(&item["timeStamp"]).map(|stamp| stamp.saturating_mul(1_000)),
        ))
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |passed| passed.as_secs())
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
    let lowered = detail.to_ascii_lowercase();
    if lowered.contains("rate limit") {
        return Err(ScreenerError::RateLimited);
    }
    if lowered.contains(PAID_CHAIN_REFUSAL) {
        return Err(ScreenerError::Upstream(PAID_CHAIN.to_owned()));
    }
    Err(refused(detail))
}

fn moves(body: &Value) -> Result<Vec<NativeMove>, ScreenerError> {
    let status = body["status"].as_str();
    if status == Some("0") {
        return Ok(Vec::new());
    }
    let items = match body["result"].as_array() {
        Some(items) if status == Some("1") => items,
        _ => {
            return Err(refused(
                body["message"]
                    .as_str()
                    .filter(|message| !message.is_empty() && *message != "OK")
                    .unwrap_or("answered without the inner transfers"),
            ));
        }
    };
    if items.len() >= WINDOW_LIMIT {
        return Err(refused("the list of inner transfers may be incomplete"));
    }
    items
        .iter()
        .filter_map(|item| inner_move(item).transpose())
        .collect()
}

fn inner_move(item: &Value) -> Result<Option<NativeMove>, ScreenerError> {
    let broken = |field: &str| refused(&format!("an inner transfer has no readable {field}"));

    match item["isError"].as_str() {
        Some("0") => {}
        Some("1") => return Ok(None),
        _ => return Err(broken("outcome")),
    }
    let kind = item["type"].as_str().ok_or_else(|| broken("type"))?;
    if DELEGATED_CALLS
        .iter()
        .any(|delegated| kind.eq_ignore_ascii_case(delegated))
    {
        return Ok(None);
    }
    let amount = item["value"]
        .as_str()
        .filter(|raw| !raw.is_empty() && raw.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|raw| U256::from_str_radix(raw, 10).ok())
        .ok_or_else(|| broken("amount"))?;
    if amount.is_zero() {
        return Ok(None);
    }
    Ok(Some(NativeMove {
        from: address(&item["from"]).ok_or_else(|| broken("sender"))?,
        to: address(&item["to"])
            .or_else(|| address(&item["contractAddress"]))
            .ok_or_else(|| broken("recipient"))?,
        amount,
    }))
}

fn whole(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|raw| raw.parse().ok()))
}

fn plain_event(item: &Value, me: &EthAddress, action: &str) -> Option<ActivityEvent> {
    if item["isError"].as_str() == Some("1") {
        return None;
    }
    let to = address(&item["to"]).or_else(|| address(&item["contractAddress"]));
    let call = item["functionName"]
        .as_str()
        .and_then(|name| name.split('(').next())
        .filter(|name| !name.is_empty());
    event(item, me, to, None, call.unwrap_or(action))
}

fn token_event(item: &Value, me: &EthAddress) -> Option<ActivityEvent> {
    let token = ActivityToken {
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
    };
    event(item, me, address(&item["to"]), Some(token), "Transfer")
}

fn event(
    item: &Value,
    me: &EthAddress,
    to: Option<EthAddress>,
    token: Option<ActivityToken>,
    action: &str,
) -> Option<ActivityEvent> {
    let (direction, counterparty) = sides(me, address(&item["from"]), to);
    Some(ActivityEvent {
        tx_hash: tx_hash(&item["hash"])?,
        block: Some(whole(&item["blockNumber"])?),
        timestamp_ms: whole(&item["timeStamp"])?.saturating_mul(1000),
        direction,
        counterparty,
        amount: token_amount(&item["value"]),
        token,
        action: action.chars().take(48).collect(),
    })
}

fn address(value: &Value) -> Option<EthAddress> {
    value
        .as_str()
        .filter(|raw| !raw.is_empty())
        .and_then(|raw| raw.parse().ok())
}

#[cfg(test)]
mod tests {
    use domain::eth::ActivityDirection;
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

    #[test]
    fn a_network_outside_the_plan_is_named_as_such() {
        let refusal = verdict(json!({
            "status": "0",
            "message": "NOTOK",
            "result": "Free API access is not supported for this chain. Please upgrade your api plan for full chain coverage. https://etherscan.io/apis"
        }));

        assert!(matches!(refusal, Err(ScreenerError::Upstream(reason)) if reason == PAID_CHAIN));
    }

    #[test]
    fn retired_networks_are_not_served() {
        for retired in [204, 324, 1101, 1284, 17000, 42170, 81457, 534352] {
            assert!(!serves(retired));
        }
        for kept in [1, 10, 56, 100, 8453, 43114] {
            assert!(serves(kept));
        }
    }

    fn inner(kind: &str, value: &str, failed: &str) -> Value {
        json!({
            "blockNumber": "1743059",
            "timeStamp": "1466489498",
            "from": "0x2cac6e4b11d6b58f6d3c1c9d5fe8faa89f60e5a2",
            "to": "0x66a1c3eaf0f1ffc28d209c0763ed0ca614f3b002",
            "value": value,
            "contractAddress": "",
            "input": "",
            "type": kind,
            "gas": "2300",
            "gasUsed": "0",
            "isError": failed,
            "errCode": ""
        })
    }

    fn listed(items: Vec<Value>) -> Result<Vec<NativeMove>, ScreenerError> {
        verdict(json!({"status": "1", "message": "OK", "result": items}))
            .and_then(|body| moves(&body))
    }

    #[test]
    fn an_inner_transfer_keeps_its_exact_amount() {
        let huge = "115792089237316195423570985008687907853269984665640564039457584007913129639935";
        let found = listed(vec![
            inner("call", "7106740000000000", "0"),
            inner("call", huge, "0"),
        ])
        .unwrap();

        assert_eq!(found.len(), 2);
        assert_eq!(found[0].amount, U256::from(7_106_740_000_000_000u64));
        assert_eq!(found[1].amount, U256::MAX);
        assert_eq!(
            found[0].from,
            "0x2cac6e4b11d6b58f6d3c1c9d5fe8faa89f60e5a2"
                .parse()
                .unwrap()
        );
        assert_eq!(
            found[0].to,
            "0x66a1c3eaf0f1ffc28d209c0763ed0ca614f3b002"
                .parse()
                .unwrap()
        );
    }

    #[test]
    fn failed_empty_and_delegated_calls_move_nothing() {
        let found = listed(vec![
            inner("call", "5", "1"),
            inner("call", "0", "0"),
            inner("delegatecall", "5", "0"),
            inner("callcode", "5", "0"),
            inner("self-destruct", "7", "0"),
        ])
        .unwrap();

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].amount, U256::from(7));
    }

    #[test]
    fn a_created_contract_receives_its_endowment() {
        let mut item = inner("create", "9", "0");
        item["to"] = json!("");
        item["contractAddress"] = json!(ME);

        assert_eq!(listed(vec![item]).unwrap()[0].to, me());
    }

    #[test]
    fn no_inner_transfers_is_an_answer() {
        assert!(listed(Vec::new()).unwrap().is_empty());
        for result in [json!([]), json!("No transactions found"), Value::Null] {
            let body = json!({"status": "0", "message": "No transactions found", "result": result});
            assert!(
                verdict(body)
                    .and_then(|body| moves(&body))
                    .unwrap()
                    .is_empty()
            );
        }
    }

    #[test]
    fn an_unclear_answer_is_not_taken_for_no_transfers() {
        let unprocessed = json!({
            "status": "2",
            "message": "Some internal transactions have not been processed",
            "result": []
        });
        for body in [
            unprocessed,
            json!({}),
            json!({"status": "1", "message": "OK", "result": "x"}),
            json!({"status": "0", "message": "NOTOK", "result": "Invalid API Key"}),
        ] {
            assert!(verdict(body).and_then(|body| moves(&body)).is_err());
        }
        for value in ["", "0x5", "1_0", "-1", "1e18"] {
            assert!(listed(vec![inner("call", value, "0")]).is_err());
        }
        let mut nowhere = inner("call", "5", "0");
        nowhere["to"] = json!("");
        assert!(listed(vec![nowhere]).is_err());
        assert!(listed(vec![json!({})]).is_err());
    }
}

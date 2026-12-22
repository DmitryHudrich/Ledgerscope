use std::{
    io,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::task::AbortHandle;

use futures::StreamExt;
use serde_json::{Value, json};

use crate::eth::{
    ClickhouseTxRepository,
    rpc::{Dialect, RpcPool, pool::SurveyNode},
};

const NODES_AT_ONCE: usize = 4;
const ATTEMPTS: u32 = 5;
const BEHIND_HEAD: u64 = 3;
const PRECISION: u64 = 16;
const OLDEST_PROBE_SHARE: u64 = 100;
const BUSY_WORDS: [&str; 5] = ["rate limit", "too many", "capacity", "timeout", "timed out"];
const ZERO_ADDRESS: &str = "0x0000000000000000000000000000000000000000";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    Blocks,
    Receipts,
    Logs,
    State,
    DebugTrace,
    ParityTrace,
}

impl Capability {
    pub const ALL: [Self; 6] = [
        Self::Blocks,
        Self::Receipts,
        Self::Logs,
        Self::State,
        Self::DebugTrace,
        Self::ParityTrace,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Blocks => "blocks",
            Self::Receipts => "receipts",
            Self::Logs => "logs",
            Self::State => "state",
            Self::DebugTrace => "debug_trace",
            Self::ParityTrace => "trace",
        }
    }

    fn bit(self) -> u8 {
        1 << self as u8
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Served {
    Unknown,
    No,
    From(u64),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NodeData {
    pub node: String,
    pub checked_at: u64,
    pub head: u64,
    pub known: u8,
    pub served: u8,
    pub earliest: Vec<u64>,
}

impl NodeData {
    fn record(&mut self, capability: Capability, found: Served) {
        match found {
            Served::Unknown => {}
            Served::No => self.known |= capability.bit(),
            Served::From(block) => {
                self.known |= capability.bit();
                self.served |= capability.bit();
                self.earliest.push(block);
            }
        }
    }

    pub fn get(&self, capability: Capability) -> Served {
        let bit = capability.bit();
        if self.known & bit == 0 {
            return Served::Unknown;
        }
        if self.served & bit == 0 {
            return Served::No;
        }
        let before = (self.served & (bit - 1)).count_ones() as usize;
        self.earliest
            .get(before)
            .map_or(Served::Unknown, |block| Served::From(*block))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reply {
    Yes,
    No,
    Unknown,
}

async fn earliest<F, Fut>(tip: u64, ask: F) -> Served
where
    F: Fn(u64) -> Fut,
    Fut: Future<Output = Reply>,
{
    match ask(tip).await {
        Reply::No => return Served::No,
        Reply::Unknown => return Served::Unknown,
        Reply::Yes => {}
    }
    let oldest = (tip / OLDEST_PROBE_SHARE).max(1);
    match ask(oldest).await {
        Reply::Yes => return Served::From(0),
        Reply::Unknown => return Served::Unknown,
        Reply::No => {}
    }
    let (mut missing, mut present) = (oldest, tip);
    while present.saturating_sub(missing) > PRECISION {
        let middle = missing + (present - missing) / 2;
        match ask(middle).await {
            Reply::Yes => present = middle,
            Reply::No => missing = middle,
            Reply::Unknown => return Served::Unknown,
        }
    }
    Served::From(present)
}

fn busy(status: u16, message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    status == 429 || status >= 500 || BUSY_WORDS.iter().any(|word| message.contains(word))
}

fn evm_reply(status: u16, body: &str) -> Option<Reply> {
    let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let error = parsed.get("error").filter(|error| !error.is_null());
    let message = error.map_or(body, |error| {
        error.get("message").and_then(Value::as_str).unwrap_or(body)
    });
    let found = parsed.get("result").is_some_and(|result| !result.is_null());
    if found {
        return Some(Reply::Yes);
    }
    if busy(status, message) {
        return None;
    }
    Some(Reply::No)
}

fn tron_reply(capability: Capability, status: u16, body: &str) -> Option<Reply> {
    if busy(status, "") {
        return None;
    }
    let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let found = match capability {
        Capability::Blocks => parsed.get("blockID").is_some(),
        _ => parsed.is_array(),
    };
    Some(if found && status == 200 {
        Reply::Yes
    } else {
        Reply::No
    })
}

fn evm_request(capability: Capability, block: u64) -> Value {
    let tag = format!("0x{block:x}");
    let call = json!({ "to": ZERO_ADDRESS });
    let (method, params) = match capability {
        Capability::Blocks => ("eth_getBlockByNumber", json!([tag, false])),
        Capability::Receipts => ("eth_getBlockReceipts", json!([tag])),
        Capability::Logs => (
            "eth_getLogs",
            json!([{ "fromBlock": tag, "toBlock": tag, "address": ZERO_ADDRESS }]),
        ),
        Capability::State => ("eth_getBalance", json!([ZERO_ADDRESS, tag])),
        Capability::DebugTrace => (
            "debug_traceCall",
            json!([call, tag, { "tracer": "callTracer" }]),
        ),
        Capability::ParityTrace => ("trace_call", json!([call, ["trace"], tag])),
    };
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
}

impl RpcPool {
    async fn survey_reply(&self, node: &SurveyNode, capability: Capability, block: u64) -> Reply {
        for attempt in 1..=ATTEMPTS {
            let answer = match self.dialect() {
                Dialect::EvmJsonRpc => self
                    .ask_node(node, "", &evm_request(capability, block))
                    .await
                    .and_then(|(status, body)| evm_reply(status, &body)),
                Dialect::TronHttp => {
                    let path = match capability {
                        Capability::Blocks => "wallet/getblockbynum",
                        _ => "wallet/gettransactioninfobyblocknum",
                    };
                    self.ask_node(node, path, &json!({ "num": block }))
                        .await
                        .and_then(|(status, body)| tron_reply(capability, status, &body))
                }
            };
            if let Some(reply) = answer {
                return reply;
            }
            tokio::time::sleep(Duration::from_secs(u64::from(attempt) * 2)).await;
        }
        Reply::Unknown
    }

    async fn survey_head(&self, node: &SurveyNode) -> Option<u64> {
        match self.dialect() {
            Dialect::EvmJsonRpc => {
                let body =
                    json!({ "jsonrpc": "2.0", "id": 1, "method": "eth_blockNumber", "params": [] });
                let (_, text) = self.ask_node(node, "", &body).await?;
                let parsed: Value = serde_json::from_str(&text).ok()?;
                let hex = parsed.get("result")?.as_str()?;
                u64::from_str_radix(hex.trim_start_matches("0x"), 16).ok()
            }
            Dialect::TronHttp => {
                let (_, text) = self
                    .ask_node(node, "wallet/getnowblock", &json!({}))
                    .await?;
                let parsed: Value = serde_json::from_str(&text).ok()?;
                parsed.pointer("/block_header/raw_data/number")?.as_u64()
            }
        }
    }

    async fn survey(&self, node: &SurveyNode) -> NodeData {
        let mut data = NodeData {
            node: node.label(),
            checked_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|elapsed| elapsed.as_secs())
                .unwrap_or_default(),
            ..NodeData::default()
        };
        let Some(head) = self.survey_head(node).await else {
            return data;
        };
        data.head = head;
        let capabilities: &[Capability] = match self.dialect() {
            Dialect::EvmJsonRpc => &Capability::ALL,
            Dialect::TronHttp => &[Capability::Blocks, Capability::Receipts],
        };
        for &capability in capabilities {
            let tip = head.saturating_sub(BEHIND_HEAD).max(1);
            let found = earliest(tip, |block| self.survey_reply(node, capability, block)).await;
            data.record(capability, found);
        }
        data
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SurveyProgress {
    pub running: bool,
    pub done: usize,
    pub total: usize,
}

pub struct NodeSurvey {
    pool: Arc<RpcPool>,
    store: ClickhouseTxRepository,
    progress: Mutex<SurveyProgress>,
    task: Mutex<Option<AbortHandle>>,
}

impl NodeSurvey {
    pub fn new(pool: Arc<RpcPool>, store: ClickhouseTxRepository) -> Self {
        Self {
            pool,
            store,
            progress: Mutex::new(SurveyProgress::default()),
            task: Mutex::new(None),
        }
    }

    fn lock(&self) -> MutexGuard<'_, SurveyProgress> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn progress(&self) -> SurveyProgress {
        *self.lock()
    }

    pub fn cancel(&self) {
        let task = self
            .task
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(task) = task {
            task.abort();
        }
        self.lock().running = false;
    }

    pub async fn nodes(&self) -> io::Result<Vec<NodeData>> {
        self.store.node_data().await
    }

    pub fn start(self: &Arc<Self>) -> bool {
        let nodes = self.pool.survey_nodes();
        {
            let mut progress = self.lock();
            if progress.running {
                return false;
            }
            *progress = SurveyProgress {
                running: true,
                done: 0,
                total: nodes.len(),
            };
        }
        let survey = self.clone();
        let spawned = tokio::spawn(async move {
            futures::stream::iter(nodes)
                .for_each_concurrent(NODES_AT_ONCE, |node| {
                    let survey = survey.clone();
                    async move {
                        let data = survey.pool.survey(&node).await;
                        if let Err(error) = survey.store.save_node_data(&data).await {
                            tracing::warn!("what {} serves was not stored: {error}", data.node);
                        }
                        survey.lock().done += 1;
                    }
                })
                .await;
            survey.lock().running = false;
        });
        *self.task.lock().unwrap_or_else(PoisonError::into_inner) = Some(spawned.abort_handle());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn kept_from(first: u64, tip: u64) -> Served {
        earliest(tip, |block| async move {
            if block >= first {
                Reply::Yes
            } else {
                Reply::No
            }
        })
        .await
    }

    #[tokio::test]
    async fn the_first_kept_block_is_found_within_the_precision() {
        assert_eq!(kept_from(0, 1_000_000).await, Served::From(0));
        let Served::From(found) = kept_from(900_000, 1_000_000).await else {
            panic!("the node serves recent blocks");
        };
        assert!((900_000..900_000 + PRECISION).contains(&found));
        assert_eq!(kept_from(2_000_000, 1_000_000).await, Served::No);
    }

    #[test]
    fn a_compact_row_gives_back_every_capability() {
        let mut data = NodeData::default();
        data.record(Capability::Blocks, Served::From(0));
        data.record(Capability::Receipts, Served::No);
        data.record(Capability::State, Served::From(77));
        data.record(Capability::DebugTrace, Served::Unknown);

        assert_eq!(data.earliest, [0, 77]);
        assert_eq!(data.get(Capability::Blocks), Served::From(0));
        assert_eq!(data.get(Capability::Receipts), Served::No);
        assert_eq!(data.get(Capability::State), Served::From(77));
        assert_eq!(data.get(Capability::DebugTrace), Served::Unknown);
    }

    #[test]
    fn a_busy_node_is_not_taken_for_one_without_the_data() {
        assert_eq!(evm_reply(429, ""), None);
        assert_eq!(
            evm_reply(
                403,
                r#"{"error":{"message":"Archive requests require a token"}}"#
            ),
            Some(Reply::No)
        );
        assert_eq!(evm_reply(200, r#"{"result":"0x0"}"#), Some(Reply::Yes));
        assert_eq!(evm_reply(200, r#"{"result":null}"#), Some(Reply::No));
    }
}

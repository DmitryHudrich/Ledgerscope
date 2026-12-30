pub(crate) mod probe;
mod retry;

pub(crate) use retry::traces;

use std::{
    collections::{HashMap, HashSet},
    io,
    sync::{
        Arc, Mutex, OnceLock, PoisonError, RwLock,
        atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};
use tokio::sync::Notify;

use alloy::{
    rpc::json_rpc::{RequestPacket, ResponsePacket},
    transports::{TransportError, TransportErrorKind, TransportFut},
};
use reqwest::{
    Client, Url,
    header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue, RETRY_AFTER},
};
use serde_json::Value;
use tokio::{sync::Semaphore, time::Instant};
use tower::Service;

use crate::eth::{
    chainlist::Chainlist,
    rate_limiter::RateLimiter,
    rpc::monitor::{CallOutcome, CallRecord, RpcMonitor, redact},
    rpc::personal::{self, PERSONAL_LABEL},
    rpc::pool::{
        probe::{Candidate, Probed},
        retry::{
            Retry, RetryKind, backoff, failed_response, http_answer, http_unreachable, retry_after,
            retryable,
        },
    },
};

const MAX_ATTEMPTS: u32 = 5;
const LIMITED_BUDGET: Duration = Duration::from_secs(120);
const LIMITED_REST: Duration = Duration::from_secs(10);
const STRIKE_PENALTY: Duration = Duration::from_millis(400);
const MAX_STRIKES: u32 = 20;
const MAX_HEAD_LAG: u64 = 5;
const SATURATED_PENALTY: Duration = Duration::from_secs(1);
const LEARN_EVERY: Duration = Duration::from_secs(120);
const LEARN_WAIT: Duration = Duration::from_secs(3);
const MISPLACED_PENALTY: Duration = Duration::from_millis(1_500);
const SHALLOW_PENALTY: Duration = Duration::from_secs(5);
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);
const LONGEST_ANSWER: Duration = Duration::from_secs(60);
const QUICK_ANSWER: Duration = Duration::from_secs(6);
const LOGS_ANSWER: Duration = Duration::from_secs(10);
const QUICK_BATCH_ANSWER: Duration = Duration::from_secs(15);
const SMALL_BATCH: usize = 16;
const SMALL_BATCH_ANSWER: Duration = Duration::from_secs(20);
const QUICK_METHODS: [&str; 13] = [
    "eth_blockNumber",
    "eth_call",
    "eth_chainId",
    "eth_getBalance",
    "eth_getCode",
    "eth_getStorageAt",
    "eth_getTransactionByHash",
    "eth_getTransactionReceipt",
    "wallet/getblock",
    "wallet/getnowblock",
    "wallet/gettransactionbyid",
    "wallet/gettransactioninfobyid",
    "internal_transactions",
];

fn patience_for(method: &str, requests: usize) -> Duration {
    if QUICK_METHODS.contains(&method) {
        if requests == 1 {
            QUICK_ANSWER
        } else {
            QUICK_BATCH_ANSWER
        }
    } else if method == "eth_getLogs" {
        LOGS_ANSWER
    } else if requests <= SMALL_BATCH {
        SMALL_BATCH_ANSWER
    } else {
        LONGEST_ANSWER
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    EvmJsonRpc,
    TronHttp,
}

impl Dialect {
    pub fn node_url(self, url: Url) -> Url {
        match self {
            Self::EvmJsonRpc => url,
            Self::TronHttp => {
                let trimmed = url.as_str().trim_end_matches('/');
                let base = trimmed.strip_suffix("/jsonrpc").unwrap_or(trimmed);
                Url::parse(base).unwrap_or(url)
            }
        }
    }
}

pub struct RpcPoolConfig {
    pub chain_id: u64,
    pub dialect: Dialect,
    pub rps: u32,
    pub own: Vec<Url>,
    pub seeds: Vec<Url>,
    pub exclude: Vec<String>,
    pub max_public: usize,
    pub headers: Vec<NodeHeader>,
    pub debug_calls: bool,
}

#[derive(Clone)]
pub struct NodeHeader {
    host: String,
    name: HeaderName,
    value: HeaderValue,
}

impl NodeHeader {
    pub fn secret(host: &str, name: &str, value: &str) -> Option<Self> {
        let mut value = HeaderValue::from_str(value.trim()).ok()?;
        value.set_sensitive(true);
        Some(Self {
            host: host.to_ascii_lowercase(),
            name: HeaderName::from_bytes(name.as_bytes()).ok()?,
            value,
        })
    }
}

pub(crate) fn headers_for(headers: &[NodeHeader], url: &Url) -> HeaderMap {
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    headers
        .iter()
        .filter(|header| header.host == host)
        .map(|header| (header.name.clone(), header.value.clone()))
        .collect()
}

#[derive(Clone)]
pub struct ManagedNode {
    pub url: Url,
    pub headers: HeaderMap,
    pub enabled: bool,
}

#[derive(Clone, Debug)]
pub struct Discovered {
    pub url: Url,
    pub latency: Duration,
    pub head: u64,
    pub lagging: bool,
}

pub struct DiscoverTick {
    pub total: usize,
    pub probed: usize,
    pub found: Option<Discovered>,
}

struct Tried<'a> {
    method: &'a str,
    requests: usize,
    attempt: u32,
    latency: Duration,
}

enum Failure<E> {
    Retry(Retry),
    Fatal(E),
}

struct NodeState {
    limiter: RateLimiter,
    unsupported: Mutex<HashSet<String>>,
    shallow: AtomicBool,
    observed_us: AtomicU64,
    strikes: AtomicU32,
}

impl NodeState {
    fn answered(&self, latency: Duration) {
        let sample = u64::try_from(latency.as_micros())
            .unwrap_or(u64::MAX)
            .max(1);
        let _ = self
            .observed_us
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |old| {
                Some(if old == 0 {
                    sample
                } else {
                    (old.saturating_mul(7).saturating_add(sample)) / 8
                })
            });
        self.strikes.store(0, Ordering::Relaxed);
    }

    fn struck(&self) {
        let _ = self
            .strikes
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |old| {
                Some((old + 1).min(MAX_STRIKES))
            });
    }

    fn cost(&self, probed: Duration) -> Duration {
        let observed = self.observed_us.load(Ordering::Relaxed);
        let latency = if observed == 0 {
            probed
        } else {
            Duration::from_micros(observed)
        };
        latency.saturating_add(STRIKE_PENALTY * self.strikes.load(Ordering::Relaxed))
    }
}

struct Node {
    url: Url,
    latency: Duration,
    state: Arc<NodeState>,
    personal: bool,
    headers: HeaderMap,
}

impl Node {
    fn host(&self) -> &str {
        self.url.host_str().unwrap_or("?")
    }

    fn label(&self) -> String {
        if self.personal {
            PERSONAL_LABEL.to_owned()
        } else {
            node_label(&self.url)
        }
    }

    fn supports(&self, method: &str) -> bool {
        !self
            .state
            .unsupported
            .lock()
            .expect("the lock is never poisoned")
            .contains(method)
    }
}

fn proof(purpose: &str, node: &Node) -> String {
    format!("{purpose} {}", node.url)
}

pub(crate) struct SurveyNode(Arc<Node>);

impl SurveyNode {
    pub(crate) fn label(&self) -> String {
        self.0.label()
    }
}

#[derive(Default)]
struct Traffic {
    calls: AtomicU64,
    sent: AtomicU64,
    received: AtomicU64,
}

impl Traffic {
    fn record(&self, sent: usize, received: usize) {
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.sent.fetch_add(sent as u64, Ordering::Relaxed);
        self.received.fetch_add(received as u64, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoolTraffic {
    pub calls: u64,
    pub sent_bytes: u64,
    pub received_bytes: u64,
}

pub struct RpcPool {
    http: Client,
    config: RpcPoolConfig,
    chainlist: Option<Arc<Chainlist>>,
    nodes: RwLock<Arc<Vec<Arc<Node>>>>,
    personal: Mutex<HashMap<String, Arc<NodeState>>>,
    managed: RwLock<Vec<ManagedNode>>,
    public_done: AtomicBool,
    scanned: AtomicBool,
    gauge: Mutex<Gauge>,
    halt: Notify,
    monitor: OnceLock<Arc<RpcMonitor>>,
    traffic: Traffic,
    proven: Mutex<HashSet<String>>,
    learned: Mutex<HashMap<String, Instant>>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NodeScan {
    pub total: usize,
    pub probed: usize,
}

#[derive(Default)]
struct Gauge {
    active: usize,
    scan: NodeScan,
}

struct Scanning<'a>(&'a Mutex<Gauge>);

impl<'a> Scanning<'a> {
    fn start(gauge: &'a Mutex<Gauge>, total: usize) -> Self {
        let mut held = gauge.lock().unwrap_or_else(PoisonError::into_inner);
        held.active += 1;
        held.scan.total += total;
        drop(held);
        Self(gauge)
    }

    fn probed(&self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .scan
            .probed += 1;
    }
}

impl Drop for Scanning<'_> {
    fn drop(&mut self) {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.active = held.active.saturating_sub(1);
        if held.active == 0 {
            held.scan = NodeScan::default();
        }
    }
}

#[derive(Clone, Debug)]
pub struct PoolNode {
    pub host: String,
    pub own: bool,
    pub probe_latency_ms: Option<u64>,
    pub shallow: bool,
    pub saturated: bool,
    pub unsupported: Vec<String>,
}

impl RpcPool {
    pub fn new(
        http: Client,
        config: RpcPoolConfig,
        chainlist: Option<Arc<Chainlist>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            http,
            config,
            chainlist,
            nodes: RwLock::new(Arc::new(Vec::new())),
            personal: Mutex::new(HashMap::new()),
            managed: RwLock::new(Vec::new()),
            public_done: AtomicBool::new(false),
            scanned: AtomicBool::new(false),
            gauge: Mutex::new(Gauge::default()),
            halt: Notify::new(),
            monitor: OnceLock::new(),
            traffic: Traffic::default(),
            proven: Mutex::new(HashSet::new()),
            learned: Mutex::new(HashMap::new()),
        })
    }

    pub fn set_public_done(&self, done: bool) {
        self.public_done.store(done, Ordering::Relaxed);
    }

    pub fn scanned(&self) -> bool {
        self.scanned.load(Ordering::Relaxed)
    }

    pub fn scanning(&self) -> Option<NodeScan> {
        let held = self.gauge.lock().unwrap_or_else(PoisonError::into_inner);
        (held.active > 0).then_some(held.scan)
    }

    pub fn stop_scan(&self) {
        self.halt.notify_waiters();
    }

    pub fn set_managed(&self, nodes: Vec<ManagedNode>) {
        let dialect = self.config.dialect;
        let nodes = nodes
            .into_iter()
            .map(|node| ManagedNode {
                url: dialect.node_url(node.url),
                ..node
            })
            .collect();
        *self.managed.write().expect("the lock is never poisoned") = nodes;
    }

    fn managed_snapshot(&self) -> Vec<ManagedNode> {
        self.managed
            .read()
            .expect("the lock is never poisoned")
            .clone()
    }

    pub fn public_urls(&self) -> Vec<Url> {
        let fixed: HashSet<String> = self
            .own()
            .map(|url| key(&url))
            .chain(self.managed_snapshot().iter().map(|node| key(&node.url)))
            .collect();
        self.snapshot()
            .iter()
            .filter(|node| !fixed.contains(&key(&node.url)))
            .map(|node| node.url.clone())
            .collect()
    }

    pub async fn discover(
        &self,
        probes: &Semaphore,
        observe: &(dyn Fn(DiscoverTick) + Sync),
    ) -> Vec<Discovered> {
        let dialect = self.config.dialect;
        let mut seen = HashSet::new();
        let candidates: Vec<Candidate> = self
            .listed()
            .into_iter()
            .filter(|url| seen.insert(key(url)) && !self.excluded(url))
            .map(|url| Candidate {
                url,
                own: false,
                headers: HeaderMap::new(),
            })
            .collect();

        let total = candidates.len();
        let done = AtomicUsize::new(0);
        observe(DiscoverTick {
            total,
            probed: 0,
            found: None,
        });
        let probed = probe::observed(
            &self.http,
            candidates,
            self.config.chain_id,
            dialect,
            probes,
            &self.config.headers,
            &|probed| {
                let probed_now = done.fetch_add(1, Ordering::Relaxed) + 1;
                observe(DiscoverTick {
                    total,
                    probed: probed_now,
                    found: probed.map(|probed| Discovered {
                        url: probed.url.clone(),
                        latency: probed.latency,
                        head: probed.head,
                        lagging: false,
                    }),
                });
            },
        )
        .await;

        let floor = head_floor(&probed);

        let mut found: Vec<Discovered> = probed
            .into_iter()
            .map(|probed| Discovered {
                url: probed.url,
                latency: probed.latency,
                head: probed.head,
                lagging: probed.head < floor,
            })
            .collect();
        found.sort_by_key(|node| (node.lagging, node.latency));
        found
    }

    pub fn watch(&self, monitor: Arc<RpcMonitor>) {
        let _ = self.monitor.set(monitor);
    }

    pub fn traffic(&self) -> PoolTraffic {
        PoolTraffic {
            calls: self.traffic.calls.load(Ordering::Relaxed),
            sent_bytes: self.traffic.sent.load(Ordering::Relaxed),
            received_bytes: self.traffic.received.load(Ordering::Relaxed),
        }
    }

    pub(crate) fn survey_nodes(&self) -> Vec<SurveyNode> {
        let mut seen = HashSet::new();
        self.snapshot()
            .iter()
            .filter(|node| !node.personal && seen.insert(node.label()))
            .map(|node| SurveyNode(node.clone()))
            .collect()
    }

    pub(crate) async fn ask_node(
        &self,
        node: &SurveyNode,
        path: &str,
        body: &Value,
    ) -> Option<(u16, String)> {
        let node = &node.0;
        let url = if path.is_empty() {
            node.url.to_string()
        } else {
            format!("{}/{path}", node.url.as_str().trim_end_matches('/'))
        };
        let payload = serde_json::to_vec(body).ok()?;
        let sent = payload.len();
        let _permit = node.state.limiter.acquire(1).await;
        let answer = self
            .http
            .post(url)
            .timeout(HTTP_TIMEOUT)
            .headers(self.headers_of(node))
            .header(CONTENT_TYPE, "application/json")
            .body(payload)
            .send()
            .await;
        let Ok(response) = answer else {
            self.traffic.record(sent, 0);
            return None;
        };
        let status = response.status().as_u16();
        let text = response.text().await.unwrap_or_default();
        self.traffic.record(sent, text.len());
        if status == 429 {
            node.state.limiter.slow_down().await;
        }
        Some((status, text))
    }

    pub fn nodes(&self) -> Vec<PoolNode> {
        let own: HashSet<String> = self
            .config
            .own
            .iter()
            .map(|url| key(&self.config.dialect.node_url(url.clone())))
            .chain(self.managed_snapshot().iter().map(|node| key(&node.url)))
            .collect();

        self.snapshot()
            .iter()
            .map(|node| {
                let mut unsupported: Vec<String> = node
                    .state
                    .unsupported
                    .lock()
                    .expect("the lock is never poisoned")
                    .iter()
                    .cloned()
                    .collect();
                unsupported.sort();
                PoolNode {
                    host: node.label(),
                    own: own.contains(&key(&node.url)),
                    probe_latency_ms: (node.latency != Duration::MAX
                        && node.latency != Duration::ZERO)
                        .then(|| node.latency.as_millis() as u64),
                    shallow: node.state.shallow.load(Ordering::Relaxed),
                    saturated: node.state.limiter.saturated(),
                    unsupported,
                }
            })
            .collect()
    }

    fn observe(&self, node: &Node, tried: &Tried<'_>, outcome: CallOutcome, detail: Option<&str>) {
        let Some(monitor) = self.monitor.get() else {
            return;
        };
        let label = node.label();
        monitor.record(CallRecord {
            chain_id: self.config.chain_id,
            node: &label,
            method: tried.method,
            requests: tried.requests,
            attempt: tried.attempt,
            latency: tried.latency,
            outcome,
            detail: detail.map(|detail| redact(detail, &[node.url.as_str()], &label)),
        });
    }

    pub fn fixed(http: Client, urls: Vec<Url>, rps: u32) -> Arc<Self> {
        Self::fixed_with(http, urls, rps, false)
    }

    pub fn fixed_with(http: Client, urls: Vec<Url>, rps: u32, debug_calls: bool) -> Arc<Self> {
        let pool = Self::new(
            http,
            RpcPoolConfig {
                chain_id: 0,
                dialect: Dialect::EvmJsonRpc,
                rps,
                own: urls.clone(),
                seeds: Vec::new(),
                exclude: Vec::new(),
                max_public: 0,
                headers: Vec::new(),
                debug_calls,
            },
            None,
        );

        let nodes = urls
            .into_iter()
            .map(|url| pool.node(url, Duration::ZERO, &HashMap::new(), HeaderMap::new()))
            .collect();
        pool.replace(nodes);

        pool
    }

    pub fn chain_id(&self) -> u64 {
        self.config.chain_id
    }

    pub fn debug_calls(&self) -> bool {
        self.config.debug_calls
    }

    pub fn dialect(&self) -> Dialect {
        self.config.dialect
    }

    pub fn len(&self) -> usize {
        self.snapshot().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn transport(self: &Arc<Self>) -> PoolTransport {
        PoolTransport { pool: self.clone() }
    }

    pub async fn rescan(&self, probes: &Semaphore) -> io::Result<()> {
        let result = self.rescan_once(probes).await;
        self.scanned.store(true, Ordering::Relaxed);
        result
    }

    async fn rescan_once(&self, probes: &Semaphore) -> io::Result<()> {
        let chain_id = self.config.chain_id;
        let candidates = self.candidates();
        let total = candidates.len();
        if total == 0 {
            self.replace(Vec::new());
            return Ok(());
        }
        let scanning = Scanning::start(&self.gauge, total);
        let probed_one = |_: Option<&probe::Probed>| scanning.probed();
        let probed = tokio::select! {
            probed = probe::observed(
                &self.http,
                candidates,
                chain_id,
                self.config.dialect,
                probes,
                &self.config.headers,
                &probed_one,
            ) => Some(probed),
            () = self.halt.notified() => None,
        };
        drop(scanning);
        let Some(probed) = probed else {
            return Ok(());
        };
        let chosen = self.choose(probed);

        let existing: HashMap<String, Arc<NodeState>> = self
            .snapshot()
            .iter()
            .map(|node| (key(&node.url), node.state.clone()))
            .collect();

        let nodes: Vec<Arc<Node>> = if chosen.is_empty() {
            if self.config.own.is_empty() {
                return Err(io::Error::other(format!(
                    "none of {total} rpc nodes of chain {chain_id} answered the probe"
                )));
            }
            tracing::warn!(
                "no rpc node of chain {chain_id} passed the probe, falling back to the configured ones"
            );
            self.own()
                .filter(|url| !self.excluded(url))
                .map(|url| self.node(url, Duration::MAX, &existing, HeaderMap::new()))
                .collect()
        } else {
            chosen
                .into_iter()
                .map(|probed| self.node(probed.url, probed.latency, &existing, probed.headers))
                .collect()
        };

        if nodes.is_empty() {
            return Err(io::Error::other(format!(
                "every rpc node of chain {chain_id} is excluded"
            )));
        }

        let summary: Vec<String> = nodes
            .iter()
            .take(3)
            .map(|node| format!("{} {}ms", node.host(), node.latency.as_millis()))
            .collect();
        tracing::info!(
            "chain {chain_id}: rpc pool holds {} of {total} nodes, fastest: {}",
            nodes.len(),
            summary.join(", ")
        );

        self.replace(nodes);
        Ok(())
    }

    fn own(&self) -> impl Iterator<Item = Url> + '_ {
        self.config
            .own
            .iter()
            .map(|url| self.config.dialect.node_url(url.clone()))
    }

    fn listed(&self) -> Vec<Url> {
        self.chainlist
            .as_ref()
            .map(|chainlist| chainlist.rpc_urls(self.config.chain_id))
            .unwrap_or_default()
            .into_iter()
            .chain(self.config.seeds.iter().cloned())
            .map(|url| self.config.dialect.node_url(url))
            .collect()
    }

    fn candidates(&self) -> Vec<Candidate> {
        let mut seen = HashSet::new();
        let mut candidates = Vec::new();

        for url in self.own() {
            if seen.insert(key(&url)) {
                candidates.push(Candidate {
                    url,
                    own: true,
                    headers: HeaderMap::new(),
                });
            }
        }

        let managed = self.managed_snapshot();
        for node in managed.iter().filter(|node| node.enabled) {
            if seen.insert(key(&node.url)) {
                candidates.push(Candidate {
                    url: node.url.clone(),
                    own: true,
                    headers: node.headers.clone(),
                });
            }
        }

        if self.config.max_public > 0
            && managed.is_empty()
            && !self.public_done.load(Ordering::Relaxed)
        {
            for url in self.listed() {
                if seen.insert(key(&url)) {
                    candidates.push(Candidate {
                        url,
                        own: false,
                        headers: HeaderMap::new(),
                    });
                }
            }
        }

        candidates.retain(|candidate| !self.excluded(&candidate.url));
        candidates
    }

    fn choose(&self, mut probed: Vec<Probed>) -> Vec<Probed> {
        let floor = head_floor(&probed);

        probed.retain(|probed| {
            if probed.head < floor {
                tracing::debug!(
                    "rpc {} stands at {} while {floor} is the least accepted, leaving it out",
                    probed.url.host_str().unwrap_or("?"),
                    probed.head
                );
            }
            probed.head >= floor
        });
        probed.sort_by_key(|probed| probed.latency);

        let mut public = 0;
        probed.retain(|probed| {
            if probed.own {
                return true;
            }
            public += 1;
            public <= self.config.max_public
        });

        probed
    }

    fn excluded(&self, url: &Url) -> bool {
        let url_key = key(url);
        let host = url.host_str();

        self.config.exclude.iter().any(|rule| {
            let rule = rule.trim().trim_end_matches('/');
            !rule.is_empty() && (url_key == rule || host == Some(rule))
        })
    }

    fn node(
        &self,
        url: Url,
        latency: Duration,
        existing: &HashMap<String, Arc<NodeState>>,
        headers: HeaderMap,
    ) -> Arc<Node> {
        let state = existing
            .get(&key(&url))
            .cloned()
            .unwrap_or_else(|| self.fresh_state());

        Arc::new(Node {
            url,
            latency,
            state,
            personal: false,
            headers,
        })
    }

    fn headers_of(&self, node: &Node) -> HeaderMap {
        let mut headers = headers_for(&self.config.headers, &node.url);
        headers.extend(node.headers.clone());
        headers
    }

    fn fresh_state(&self) -> Arc<NodeState> {
        Arc::new(NodeState {
            limiter: RateLimiter::new(self.config.rps),
            unsupported: Mutex::new(HashSet::new()),
            shallow: AtomicBool::new(false),
            observed_us: AtomicU64::new(0),
            strikes: AtomicU32::new(0),
        })
    }

    fn personal_nodes(&self) -> Vec<Arc<Node>> {
        let found = personal::current(self.config.chain_id);
        if found.is_empty() {
            return Vec::new();
        }

        let mut states = self.personal.lock().expect("the lock is never poisoned");
        found
            .into_iter()
            .map(|(url, headers)| {
                let url = self.config.dialect.node_url(url);
                let state = states
                    .entry(key(&url))
                    .or_insert_with(|| self.fresh_state())
                    .clone();
                Arc::new(Node {
                    url,
                    latency: Duration::ZERO,
                    state,
                    personal: true,
                    headers,
                })
            })
            .collect()
    }

    fn snapshot(&self) -> Arc<Vec<Arc<Node>>> {
        self.nodes
            .read()
            .expect("the lock is never poisoned")
            .clone()
    }

    fn replace(&self, nodes: Vec<Arc<Node>>) {
        *self.nodes.write().expect("the lock is never poisoned") = Arc::new(nodes);
    }

    fn proven(&self, purpose: &str, node: &Node) -> bool {
        self.proven
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&proof(purpose, node))
    }

    fn scarce(&self, node: &Node) -> bool {
        self.proven
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|proof| {
                proof
                    .split_once(' ')
                    .is_some_and(|(_, url)| url == node.url.as_str())
            })
    }

    fn prove(&self, purpose: &str, node: &Node) {
        self.proven
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(proof(purpose, node));
    }

    async fn pick(
        &self,
        method: &str,
        prefer: Option<&str>,
        tried: &[Url],
        skip: &[Url],
    ) -> Option<Arc<Node>> {
        let personal = self.personal_nodes();
        let nodes = self.snapshot();
        let supporting: Vec<&Arc<Node>> = personal
            .iter()
            .chain(nodes.iter())
            .filter(|node| node.supports(method) && !skip.contains(&node.url))
            .collect();
        let fresh: Vec<&Arc<Node>> = supporting
            .iter()
            .copied()
            .filter(|node| !tried.contains(&node.url))
            .collect();
        let choices = if fresh.is_empty() { supporting } else { fresh };

        let now = Instant::now();
        let mut best: Option<(Duration, &Arc<Node>)> = None;

        for node in choices {
            let wait = node
                .state
                .limiter
                .ready_at()
                .await
                .saturating_duration_since(now);
            let mut penalty = Duration::ZERO;
            if node.state.limiter.saturated() {
                penalty += SATURATED_PENALTY;
            }
            if node.state.shallow.load(Ordering::Relaxed) {
                penalty += SHALLOW_PENALTY;
            }
            let misplaced = match prefer {
                Some(purpose) => !self.proven(purpose, node),
                None => self.scarce(node),
            };
            if misplaced {
                penalty += MISPLACED_PENALTY;
            }
            let score = wait
                .saturating_add(node.state.cost(node.latency))
                .saturating_add(penalty);

            if best.is_none_or(|(best, _)| score < best) {
                best = Some((score, node));
            }
        }

        best.map(|(_, node)| node.clone())
    }

    pub async fn post_json(
        &self,
        path: &str,
        body: &Value,
        useful: impl Fn(&Value) -> bool,
    ) -> io::Result<Value> {
        let path = path.trim_start_matches('/');
        let useful = &useful;
        self.attempt(
            path,
            1,
            |node| async move { self.post_to(&node, path, body, useful).await },
            io::Error::other,
        )
        .await
    }

    async fn post_to(
        &self,
        node: &Node,
        path: &str,
        body: &Value,
        useful: &impl Fn(&Value) -> bool,
    ) -> Result<Value, Failure<io::Error>> {
        let url = format!("{}/{path}", node.url.as_str().trim_end_matches('/'));
        let payload = serde_json::to_vec(body).map_err(|error| Failure::Fatal(error.into()))?;
        let sent = payload.len();
        let answer = self
            .http
            .post(url)
            .timeout(HTTP_TIMEOUT)
            .headers(self.headers_of(node))
            .header(CONTENT_TYPE, "application/json")
            .body(payload)
            .send()
            .await;

        match answer {
            Ok(response) => {
                let status = response.status();
                let text = response.text().await.unwrap_or_default();
                self.traffic.record(sent, text.len());
                http_answer(status, &text, useful)
            }
            Err(error) => {
                self.traffic.record(sent, 0);
                Err(Failure::Retry(http_unreachable(&error)))
            }
        }
    }

    pub async fn learn_who_serves(
        &self,
        purpose: &str,
        path: &str,
        probe: &Value,
        useful: impl Fn(&Value) -> bool,
        serves: impl Fn(&Value) -> bool,
    ) {
        {
            let mut asked = self.learned.lock().unwrap_or_else(PoisonError::into_inner);
            if asked
                .get(purpose)
                .is_some_and(|at| at.elapsed() < LEARN_EVERY)
            {
                return;
            }
            asked.insert(purpose.to_owned(), Instant::now());
        }
        let personal = self.personal_nodes();
        let nodes = self.snapshot();
        let (useful, serves) = (&useful, &serves);
        let asks = personal
            .iter()
            .chain(nodes.iter())
            .filter(|node| node.supports(purpose) && !self.proven(purpose, node))
            .map(|node| async move {
                let _permit = node.state.limiter.acquire(1).await;
                if let Ok(answer) = self.post_to(node, path, probe, useful).await
                    && serves(&answer)
                {
                    self.prove(purpose, node);
                }
            });
        let _ = tokio::time::timeout(LEARN_WAIT, futures::future::join_all(asks)).await;
    }

    pub async fn post_json_preferring(
        &self,
        purpose: &str,
        path: &str,
        body: &Value,
        useful: impl Fn(&Value) -> bool,
        serves: impl Fn(&Value) -> bool,
    ) -> io::Result<Value> {
        let path = path.trim_start_matches('/');
        let useful = &useful;
        let serves = &serves;

        self.attempt_preferring(
            path,
            Some(purpose),
            1,
            |node| async move {
                let answer = self.post_to(&node, path, body, useful).await?;
                if serves(&answer) {
                    self.prove(purpose, &node);
                }
                Ok(answer)
            },
            io::Error::other,
        )
        .await
    }

    pub fn any_proven(&self, purpose: &str) -> bool {
        self.personal_nodes()
            .iter()
            .chain(self.snapshot().iter())
            .any(|node| self.proven(purpose, node))
    }

    pub async fn proven_within(&self, purpose: &str, wait: Duration) -> bool {
        let soon = Instant::now() + wait;
        for node in self.personal_nodes().iter().chain(self.snapshot().iter()) {
            if self.proven(purpose, node) && node.state.limiter.ready_at().await <= soon {
                return true;
            }
        }
        false
    }

    pub async fn post_json_proven(
        &self,
        purpose: &str,
        path: &str,
        body: &Value,
        probe: &Value,
        useful: impl Fn(&Value) -> bool,
        serves: impl Fn(&Value) -> bool,
    ) -> io::Result<Value> {
        let path = path.trim_start_matches('/');
        let useful = &useful;
        let serves = &serves;

        self.attempt_preferring(
            purpose,
            Some(purpose),
            1,
            |node| async move {
                let answer = self.post_to(&node, path, body, useful).await?;
                if serves(&answer) {
                    self.prove(purpose, &node);
                    return Ok(answer);
                }
                if self.proven(purpose, &node) {
                    return Ok(answer);
                }
                if serves(&self.post_to(&node, path, probe, useful).await?) {
                    self.prove(purpose, &node);
                    return Ok(answer);
                }
                Err(Failure::Retry(Retry::unsupported(
                    "leaves the wanted part out of its answers".to_owned(),
                )))
            },
            io::Error::other,
        )
        .await
    }

    async fn send(&self, request: RequestPacket) -> Result<ResponsePacket, TransportError> {
        if !self.config.debug_calls
            && let Some(method) = request.method_names().find(|method| traces(method))
        {
            return Err(TransportErrorKind::custom_str(&format!(
                "{method} is not sent, rpc.debug_calls is off"
            )));
        }
        let requests = request.len();
        let method = request
            .method_names()
            .next()
            .unwrap_or("rpc request")
            .to_owned();

        self.attempt(
            &method,
            requests,
            |node| {
                let request = request.clone();
                let method = method.clone();
                async move {
                    match self.exchange(&node, &request).await {
                        Ok(response) => match failed_response(&response, requests, &method) {
                            Some(retry) => Err(Failure::Retry(retry)),
                            None => Ok(response),
                        },
                        Err(error) => match retryable(error, &method) {
                            Ok(retry) => Err(Failure::Retry(retry)),
                            Err(error) => Err(Failure::Fatal(error)),
                        },
                    }
                }
            },
            |message| TransportErrorKind::custom_str(&message),
        )
        .await
    }

    async fn exchange(
        &self,
        node: &Node,
        request: &RequestPacket,
    ) -> Result<ResponsePacket, TransportError> {
        let payload = serde_json::to_vec(request).map_err(TransportError::ser_err)?;
        let sent = payload.len();
        let answer = self
            .http
            .post(node.url.clone())
            .headers(self.headers_of(node))
            .header(CONTENT_TYPE, "application/json")
            .body(payload)
            .send()
            .await;
        let response = match answer {
            Ok(response) => response,
            Err(error) => {
                self.traffic.record(sent, 0);
                return Err(TransportErrorKind::custom(error));
            }
        };

        let status = response.status();
        let after = response
            .headers()
            .get(RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(retry_after);
        let body = response.bytes().await;
        self.traffic
            .record(sent, body.as_ref().map_or(0, |body| body.len()));
        let body = body.map_err(TransportErrorKind::custom)?;

        if !status.is_success() {
            return Err(TransportErrorKind::http_error_with_retry_after(
                status.as_u16(),
                String::from_utf8_lossy(&body).into_owned(),
                after,
            ));
        }
        serde_json::from_slice(&body)
            .map_err(|error| TransportError::deser_err(error, String::from_utf8_lossy(&body)))
    }

    async fn attempt<T, E, F, Fut>(
        &self,
        method: &str,
        requests: usize,
        call: F,
        give_up: impl Fn(String) -> E,
    ) -> Result<T, E>
    where
        E: std::fmt::Display,
        F: Fn(Arc<Node>) -> Fut,
        Fut: Future<Output = Result<T, Failure<E>>>,
    {
        self.attempt_preferring(method, None, requests, call, give_up)
            .await
    }

    async fn attempt_preferring<T, E, F, Fut>(
        &self,
        method: &str,
        prefer: Option<&str>,
        requests: usize,
        call: F,
        give_up: impl Fn(String) -> E,
    ) -> Result<T, E>
    where
        E: std::fmt::Display,
        F: Fn(Arc<Node>) -> Fut,
        Fut: Future<Output = Result<T, Failure<E>>>,
    {
        let mut tried = Vec::new();
        let mut attempt = 1;
        let mut failures = 0;
        let mut skip: Vec<Url> = Vec::new();
        let mut last_reason: Option<String> = None;
        let began = Instant::now();

        loop {
            let Some(node) = self.pick(method, prefer, &tried, &skip).await else {
                return Err(give_up(match last_reason {
                    Some(reason) if !skip.is_empty() => format!(
                        "no rpc node of chain {} holds what {method} asked for, the last said: {reason}",
                        self.config.chain_id
                    ),
                    _ => format!(
                        "no rpc node of chain {} serves {method}",
                        self.config.chain_id
                    ),
                }));
            };

            let Some(permit) = node.state.limiter.acquire_awake(requests).await else {
                if began.elapsed() >= LIMITED_BUDGET {
                    return Err(give_up(format!(
                        "every rpc node of chain {} rests from {method}",
                        self.config.chain_id
                    )));
                }
                continue;
            };
            let started = Instant::now();
            let patience = patience_for(method, requests);
            let answer = match tokio::time::timeout(patience, call(node.clone())).await {
                Ok(answer) => answer,
                Err(_) => Err(Failure::Retry(Retry {
                    kind: RetryKind::Busy,
                    reason: format!("no answer in {} s", patience.as_secs()),
                    after: None,
                })),
            };
            let shot = Tried {
                method,
                requests,
                attempt,
                latency: started.elapsed(),
            };
            drop(permit);

            let retry = match answer {
                Ok(answer) => {
                    node.state.answered(shot.latency);
                    node.state.limiter.speed_up().await;
                    self.observe(&node, &shot, CallOutcome::Ok, None);
                    return Ok(answer);
                }
                Err(Failure::Fatal(error)) => {
                    let detail = error.to_string();
                    self.observe(&node, &shot, CallOutcome::Failed, Some(&detail));
                    return Err(error);
                }
                Err(Failure::Retry(retry)) => retry,
            };

            let exhausted = match retry.kind {
                RetryKind::Limited => {
                    node.state.struck();
                    began.elapsed() >= LIMITED_BUDGET
                }
                RetryKind::Shallow | RetryKind::Unsupported => {
                    skip.push(node.url.clone());
                    false
                }
                RetryKind::Busy => {
                    node.state.struck();
                    failures += 1;
                    failures >= MAX_ATTEMPTS
                }
            };
            let outcome = if exhausted {
                CallOutcome::GaveUp
            } else {
                match retry.kind {
                    RetryKind::Busy | RetryKind::Limited => CallOutcome::Busy,
                    RetryKind::Unsupported => CallOutcome::Unsupported,
                    RetryKind::Shallow => CallOutcome::Shallow,
                }
            };
            self.observe(&node, &shot, outcome, Some(&retry.reason));

            if exhausted {
                tracing::warn!(
                    "chain {}: {method} gave up after {attempt} attempts, the last on {}: {}",
                    self.config.chain_id,
                    node.host(),
                    retry.reason
                );
                return Err(give_up(format!(
                    "{method} gave up after {attempt} attempts: {}",
                    retry.reason
                )));
            }

            self.cool_down(&node, method, &retry, failures.max(1)).await;
            last_reason = Some(retry.reason);
            if !tried.contains(&node.url) {
                tried.push(node.url.clone());
            }
            attempt += 1;
        }
    }

    async fn cool_down(&self, node: &Node, method: &str, retry: &Retry, attempt: u32) {
        match retry.kind {
            RetryKind::Unsupported => {
                tracing::info!(
                    "rpc {} does not serve {method}: {}",
                    node.host(),
                    retry.reason
                );
                node.state
                    .unsupported
                    .lock()
                    .expect("the lock is never poisoned")
                    .insert(method.to_owned());
            }
            RetryKind::Shallow => {
                if !node.state.shallow.swap(true, Ordering::Relaxed) {
                    tracing::info!(
                        "rpc {} keeps a short history, asking it last from now on: {}",
                        node.host(),
                        retry.reason
                    );
                }
            }
            RetryKind::Busy | RetryKind::Limited => {
                if retry.kind == RetryKind::Limited {
                    node.state.limiter.slow_down().await;
                }
                let delay = match (retry.after, retry.kind) {
                    (Some(after), _) => after,
                    (None, RetryKind::Limited) => LIMITED_REST,
                    (None, _) => backoff(attempt),
                };
                tracing::debug!(
                    "{method} attempt {attempt} on {} failed ({}), resting it for {delay:?}",
                    node.host(),
                    retry.reason
                );
                node.state.limiter.throttle(delay).await;
            }
        }
    }
}

const SHOWN_SEGMENT: usize = 12;

fn head_floor(probed: &[Probed]) -> u64 {
    let mut heads: Vec<u64> = probed.iter().map(|probed| probed.head).collect();
    heads.sort_unstable();
    let median = heads.get(heads.len() / 2).copied().unwrap_or(0);
    let spread = heads.last().map_or(0, |&highest| highest - median);
    median.saturating_sub(MAX_HEAD_LAG.max(spread.saturating_mul(2)))
}

pub fn node_label(url: &Url) -> String {
    let host = url.host_str().unwrap_or("?");
    let path: Vec<String> = url
        .path_segments()
        .into_iter()
        .flatten()
        .filter(|segment| !segment.is_empty())
        .map(|segment| {
            if segment.chars().count() <= SHOWN_SEGMENT {
                segment.to_owned()
            } else {
                let tail: String = segment
                    .chars()
                    .rev()
                    .take(4)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                format!("…{tail}")
            }
        })
        .collect();
    match url.port() {
        Some(port) if path.is_empty() => format!("{host}:{port}"),
        Some(port) => format!("{host}:{port}/{}", path.join("/")),
        None if path.is_empty() => host.to_owned(),
        None => format!("{host}/{}", path.join("/")),
    }
}

fn key(url: &Url) -> String {
    url.as_str().trim_end_matches('/').to_owned()
}

#[derive(Clone)]
pub struct PoolTransport {
    pool: Arc<RpcPool>,
}

impl Service<RequestPacket> for PoolTransport {
    type Response = ResponsePacket;
    type Error = TransportError;
    type Future = TransportFut<'static>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: RequestPacket) -> Self::Future {
        let pool = self.pool.clone();
        Box::pin(async move { pool.send(request).await })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool(exclude: &[&str], max_public: usize) -> Arc<RpcPool> {
        RpcPool::new(
            Client::new(),
            RpcPoolConfig {
                chain_id: 1,
                dialect: Dialect::EvmJsonRpc,
                rps: 10,
                own: Vec::new(),
                seeds: Vec::new(),
                exclude: exclude.iter().map(|rule| (*rule).to_owned()).collect(),
                max_public,
                headers: Vec::new(),
                debug_calls: false,
            },
            None,
        )
    }

    fn probed(url: &str, own: bool, latency_ms: u64, head: u64) -> Probed {
        Probed {
            url: Url::parse(url).unwrap(),
            own,
            headers: HeaderMap::new(),
            latency: Duration::from_millis(latency_ms),
            head,
        }
    }

    #[test]
    fn a_hung_node_is_waited_for_by_the_weight_of_the_question() {
        assert_eq!(patience_for("eth_call", 1), QUICK_ANSWER);
        assert_eq!(patience_for("eth_call", 50), QUICK_BATCH_ANSWER);
        assert_eq!(patience_for("eth_getLogs", 1), LOGS_ANSWER);
        assert_eq!(patience_for("eth_getBlockReceipts", 7), SMALL_BATCH_ANSWER);
        assert_eq!(patience_for("eth_getBlockReceipts", 100), LONGEST_ANSWER);
    }

    #[test]
    fn a_node_label_tells_paths_apart_but_hides_keys() {
        let label = |raw: &str| node_label(&Url::parse(raw).unwrap());

        assert_eq!(
            label("https://rpc.mevblocker.io/fast"),
            "rpc.mevblocker.io/fast"
        );
        assert_eq!(label("https://rpc.mevblocker.io/"), "rpc.mevblocker.io");
        assert_eq!(
            label("https://mainnet.infura.io/v3/0123456789abcdef0123456789abcdef"),
            "mainnet.infura.io/v3/…cdef"
        );
        assert_eq!(label("http://127.0.0.1:8545"), "127.0.0.1:8545");
    }

    #[test]
    fn excludes_by_url_or_host() {
        let pool = pool(&["https://a.example/rpc/", "b.example"], 4);

        assert!(pool.excluded(&Url::parse("https://a.example/rpc").unwrap()));
        assert!(pool.excluded(&Url::parse("https://b.example/anything").unwrap()));
        assert!(!pool.excluded(&Url::parse("https://a.example/other").unwrap()));
    }

    #[test]
    fn keeps_the_fastest_public_nodes_and_every_own_one() {
        let chosen = pool(&[], 2).choose(vec![
            probed("https://slow.example", false, 300, 100),
            probed("https://mine.example", true, 900, 100),
            probed("https://fast.example", false, 50, 100),
            probed("https://mid.example", false, 120, 100),
            probed("https://stale.example", false, 10, 90),
            probed("https://jittery.example", false, 400, 98),
        ]);

        let hosts: Vec<_> = chosen
            .iter()
            .map(|probed| probed.url.host_str().unwrap())
            .collect();
        assert_eq!(hosts, ["fast.example", "mid.example", "mine.example"]);
    }

    #[tokio::test]
    async fn a_personal_node_goes_first_only_for_its_owner() {
        let pool = RpcPool::fixed(
            Client::new(),
            vec![Url::parse("https://shared.example").unwrap()],
            10,
        );
        let mine = || {
            personal::PersonalNodes::new(std::collections::BTreeMap::from([(
                0,
                vec![application::account::RpcNode {
                    id: domain::account::RpcNodeId::new(),
                    user_id: domain::account::UserId::new(),
                    chain_id: 0,
                    url: "https://mine.example/key".to_owned(),
                    headers: Vec::new(),
                    enabled: true,
                    created_at: time::OffsetDateTime::now_utc(),
                }],
            )]))
        };

        let picked = mine()
            .scope(pool.pick("eth_blockNumber", None, &[], &[]))
            .await
            .unwrap();
        assert!(picked.personal);
        assert_eq!(picked.label(), PERSONAL_LABEL);

        let fallback = mine()
            .scope(pool.pick(
                "eth_blockNumber",
                None,
                std::slice::from_ref(&picked.url),
                &[],
            ))
            .await
            .unwrap();
        assert_eq!(fallback.host(), "shared.example");

        let anonymous = pool.pick("eth_blockNumber", None, &[], &[]).await.unwrap();
        assert_eq!(anonymous.host(), "shared.example");
    }

    #[tokio::test]
    async fn a_node_with_rare_data_is_kept_for_it() {
        let urls = ["https://rare.example/", "https://plain.example/"];
        let pool = RpcPool::fixed(
            Client::new(),
            urls.iter().map(|url| Url::parse(url).unwrap()).collect(),
            10,
        );
        let rare = pool
            .snapshot()
            .iter()
            .find(|node| node.host() == "rare.example")
            .cloned()
            .unwrap();
        pool.prove("inner", &rare);

        let plain = pool.pick("getcontract", None, &[], &[]).await.unwrap();
        assert_eq!(plain.host(), "plain.example");
        let wanted = pool.pick("infos", Some("inner"), &[], &[]).await.unwrap();
        assert_eq!(wanted.host(), "rare.example");
    }
}

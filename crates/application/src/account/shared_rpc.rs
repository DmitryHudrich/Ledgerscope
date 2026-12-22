use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
};

use time::OffsetDateTime;
use tokio::task::AbortHandle;

use domain::account::RpcNodeId;

use crate::account::{
    AccountError, StoreError,
    model::{DiscoverStep, Discovery, RpcHeader, SharedRpcNode},
    ports::{RpcNodeProbe, RpcPoolControl, SharedRpcStore},
    rpc_nodes::{HeaderEdit, NO_SECRETS_KEY, clean_headers, clean_url, merge_headers},
};

pub const SOURCE_MANUAL: &str = "manual";
pub const SOURCE_CHAINLIST: &str = "chainlist";

const MAX_PER_CHAIN: usize = 200;

#[derive(Default)]
pub struct SharedRpcEdit {
    pub url: Option<String>,
    pub headers: Option<Vec<HeaderEdit>>,
    pub enabled: Option<bool>,
}

pub struct SharedRpcService {
    store: Arc<dyn SharedRpcStore>,
    probe: Arc<dyn RpcNodeProbe>,
    control: Arc<dyn RpcPoolControl>,
    discoveries: Mutex<HashMap<u64, Discovery>>,
    running: Mutex<HashMap<u64, AbortHandle>>,
}

impl SharedRpcService {
    pub fn new(
        store: Arc<dyn SharedRpcStore>,
        probe: Arc<dyn RpcNodeProbe>,
        control: Arc<dyn RpcPoolControl>,
    ) -> Self {
        Self {
            store,
            probe,
            control,
            discoveries: Mutex::new(HashMap::new()),
            running: Mutex::new(HashMap::new()),
        }
    }

    pub async fn list(&self, chain_id: Option<u64>) -> Result<Vec<SharedRpcNode>, AccountError> {
        Ok(self.store.list(chain_id).await?)
    }

    pub async fn add(
        &self,
        chain_id: u64,
        url: &str,
        headers: Vec<RpcHeader>,
    ) -> Result<SharedRpcNode, AccountError> {
        let url = clean_url(url)?;
        let headers = clean_headers(headers)?;
        self.require_sealing(&headers)?;
        self.ensure_room(chain_id, 1).await?;

        let url = self
            .probe
            .probe(chain_id, url, &headers)
            .await
            .map_err(AccountError::Invalid)?;
        let node = self.fresh(chain_id, url, headers, SOURCE_MANUAL);
        self.store.insert(&node).await?;
        self.apply(chain_id).await;
        Ok(node)
    }

    pub async fn add_discovered(
        &self,
        chain_id: u64,
        urls: Vec<String>,
    ) -> Result<(Vec<SharedRpcNode>, Vec<(String, String)>), AccountError> {
        self.ensure_room(chain_id, urls.len()).await?;

        let mut added = Vec::new();
        let mut failed = Vec::new();
        for raw in urls {
            let url = match clean_url(&raw) {
                Ok(url) => url.to_owned(),
                Err(error) => {
                    failed.push((raw, error.to_string()));
                    continue;
                }
            };
            let url = match self.probe.probe(chain_id, &url, &[]).await {
                Ok(url) => url,
                Err(reason) => {
                    failed.push((raw, reason));
                    continue;
                }
            };
            let node = self.fresh(chain_id, url, Vec::new(), SOURCE_CHAINLIST);
            match self.store.insert(&node).await {
                Ok(()) => added.push(node),
                Err(StoreError::Conflict(_)) => {}
                Err(error) => return Err(error.into()),
            }
        }
        if !added.is_empty() {
            self.apply(chain_id).await;
        }
        Ok((added, failed))
    }

    pub async fn discovered(&self) -> Result<Vec<u64>, AccountError> {
        Ok(self.store.discovered().await?)
    }

    pub async fn mark_discovered(&self, chain_id: u64) -> Result<(), AccountError> {
        Ok(self.store.mark_discovered(chain_id).await?)
    }

    pub async fn seed(&self, chain_id: u64, urls: Vec<String>) -> Result<usize, AccountError> {
        let mut stored = 0;
        for url in urls.into_iter().take(MAX_PER_CHAIN) {
            let node = self.fresh(chain_id, url, Vec::new(), SOURCE_CHAINLIST);
            match self.store.insert(&node).await {
                Ok(()) => stored += 1,
                Err(StoreError::Conflict(_)) => {}
                Err(error) => return Err(error.into()),
            }
        }
        self.store.mark_discovered(chain_id).await?;
        Ok(stored)
    }

    pub async fn update(
        &self,
        id: RpcNodeId,
        edit: SharedRpcEdit,
    ) -> Result<SharedRpcNode, AccountError> {
        let mut node = self
            .store
            .get(id)
            .await?
            .ok_or(AccountError::NotFound("rpc node"))?;

        let mut reshaped = false;
        if let Some(url) = edit
            .url
            .as_deref()
            .map(str::trim)
            .filter(|url| !url.is_empty())
        {
            node.url = clean_url(url)?.to_owned();
            reshaped = true;
        }
        if let Some(edits) = edit.headers {
            node.headers = merge_headers(&node.headers, edits)?;
            reshaped = true;
        }
        if let Some(enabled) = edit.enabled {
            node.enabled = enabled;
        }

        self.require_sealing(&node.headers)?;

        if reshaped {
            node.url = self
                .probe
                .probe(node.chain_id, &node.url, &node.headers)
                .await
                .map_err(AccountError::Invalid)?;
        }

        if !self.store.update(&node).await? {
            return Err(AccountError::NotFound("rpc node"));
        }
        self.apply(node.chain_id).await;
        Ok(node)
    }

    pub async fn delete(&self, id: RpcNodeId) -> Result<(), AccountError> {
        match self.store.delete(id).await? {
            Some(chain_id) => {
                self.apply(chain_id).await;
                Ok(())
            }
            None => Err(AccountError::NotFound("rpc node")),
        }
    }

    pub async fn start_discovery(
        self: &Arc<Self>,
        chain_id: u64,
        refresh: bool,
    ) -> Result<Discovery, AccountError> {
        {
            let mut jobs = self.jobs();
            if let Some(job) = jobs.get(&chain_id)
                && job.running
            {
                return Ok(job.clone());
            }
            jobs.insert(
                chain_id,
                Discovery {
                    running: true,
                    total: 0,
                    probed: 0,
                    found: Vec::new(),
                    error: None,
                    started_at: OffsetDateTime::now_utc(),
                },
            );
        }
        let service = Arc::clone(self);
        let task = tokio::spawn(async move {
            let observe = |step: DiscoverStep| {
                let mut jobs = service.jobs();
                if let Some(job) = jobs.get_mut(&chain_id) {
                    job.total = step.total;
                    job.probed = job.probed.max(step.probed);
                    if let Some(node) = step.found
                        && !job.found.iter().any(|(known, _)| known.url == node.url)
                    {
                        job.found.push((node, false));
                    }
                }
            };
            let outcome = service.control.discover(chain_id, refresh, &observe).await;
            let mut jobs = service.jobs();
            if let Some(job) = jobs.get_mut(&chain_id) {
                job.running = false;
                match outcome {
                    Ok(found) => {
                        job.probed = job.total;
                        job.found = found.into_iter().map(|node| (node, false)).collect();
                    }
                    Err(error) => job.error = Some(error),
                }
            }
        });
        self.handles().insert(chain_id, task.abort_handle());
        self.discovery(chain_id)
            .await?
            .ok_or(AccountError::NotFound("discovery"))
    }

    pub async fn discovery(&self, chain_id: u64) -> Result<Option<Discovery>, AccountError> {
        let Some(mut job) = self.jobs().get(&chain_id).cloned() else {
            return Ok(None);
        };
        let kept: Vec<String> = self
            .store
            .list(Some(chain_id))
            .await?
            .into_iter()
            .map(|node| node.url.trim_end_matches('/').to_owned())
            .collect();
        for (node, added) in &mut job.found {
            *added = kept.iter().any(|url| url == node.url.trim_end_matches('/'));
        }
        if job.running {
            job.found
                .sort_by_key(|(node, _)| (node.lagging, node.latency_ms));
        }
        Ok(Some(job))
    }

    pub fn cancel_discovery(&self, chain_id: u64) {
        if let Some(task) = self.handles().remove(&chain_id) {
            task.abort();
        }
        if let Some(job) = self.jobs().get_mut(&chain_id)
            && job.running
        {
            job.running = false;
            job.error = Some("Cancelled".to_owned());
        }
    }

    fn handles(&self) -> MutexGuard<'_, HashMap<u64, AbortHandle>> {
        self.running
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn discovery_jobs(&self) -> Vec<(u64, Discovery)> {
        self.jobs()
            .iter()
            .map(|(chain_id, job)| (*chain_id, job.clone()))
            .collect()
    }

    fn jobs(&self) -> MutexGuard<'_, HashMap<u64, Discovery>> {
        self.discoveries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn require_sealing(&self, headers: &[RpcHeader]) -> Result<(), AccountError> {
        if headers.is_empty() || self.store.encrypts() {
            Ok(())
        } else {
            Err(AccountError::invalid(NO_SECRETS_KEY))
        }
    }

    async fn ensure_room(&self, chain_id: u64, more: usize) -> Result<(), AccountError> {
        let held = self.store.list(Some(chain_id)).await?.len();
        if held + more > MAX_PER_CHAIN {
            return Err(AccountError::invalid(format!(
                "at most {MAX_PER_CHAIN} shared nodes per chain"
            )));
        }
        Ok(())
    }

    fn fresh(
        &self,
        chain_id: u64,
        url: String,
        headers: Vec<RpcHeader>,
        source: &str,
    ) -> SharedRpcNode {
        SharedRpcNode {
            id: RpcNodeId::new(),
            chain_id,
            url,
            headers,
            enabled: true,
            source: source.to_owned(),
            created_at: OffsetDateTime::now_utc(),
        }
    }

    async fn apply(&self, chain_id: u64) {
        let nodes = match self.store.list(Some(chain_id)).await {
            Ok(nodes) => nodes,
            Err(error) => {
                tracing::warn!(
                    "could not reload the shared rpc nodes of chain {chain_id}: {error}"
                );
                return;
            }
        };
        if let Err(error) = self.control.apply(chain_id, &nodes).await {
            tracing::warn!("the rpc pool of chain {chain_id} did not take the nodes: {error}");
        }
    }
}

use std::sync::Arc;

use application::account::{DiscoveredNode, RpcPoolControl, SharedRpcNode};

use crate::eth::rpc::{RpcFleet, personal::header_map, pool::ManagedNode};

pub fn managed(nodes: &[SharedRpcNode]) -> Vec<ManagedNode> {
    nodes
        .iter()
        .filter_map(|node| {
            let url = match reqwest::Url::parse(&node.url) {
                Ok(url) => url,
                Err(error) => {
                    tracing::warn!(
                        "skipping a stored shared rpc of chain {}: {error}",
                        node.chain_id
                    );
                    return None;
                }
            };
            let headers = match header_map(&node.headers) {
                Ok(headers) => headers,
                Err(error) => {
                    tracing::warn!(
                        "skipping a stored shared rpc of chain {}: {error}",
                        node.chain_id
                    );
                    return None;
                }
            };
            Some(ManagedNode {
                url,
                headers,
                enabled: node.enabled,
            })
        })
        .collect()
}

pub struct FleetControl {
    fleet: Arc<RpcFleet>,
}

impl FleetControl {
    pub fn new(fleet: Arc<RpcFleet>) -> Self {
        Self { fleet }
    }
}

#[async_trait::async_trait]
impl RpcPoolControl for FleetControl {
    async fn apply(&self, chain_id: u64, nodes: &[SharedRpcNode]) -> Result<(), String> {
        self.fleet
            .reload(chain_id, managed(nodes))
            .await
            .map_err(|error| error.to_string())
    }

    async fn discover(&self, chain_id: u64, refresh: bool) -> Result<Vec<DiscoveredNode>, String> {
        let found = self.fleet.discover(chain_id, refresh).await?;
        Ok(found
            .into_iter()
            .map(|node| DiscoveredNode {
                url: node.url.as_str().trim_end_matches('/').to_owned(),
                latency_ms: u64::try_from(node.latency.as_millis()).unwrap_or(u64::MAX),
                head: node.head,
                lagging: node.lagging,
            })
            .collect())
    }
}

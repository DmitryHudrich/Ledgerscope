use std::{collections::BTreeMap, sync::Arc};

use time::OffsetDateTime;

use domain::account::RpcNodeId;

use crate::account::{
    AccountError,
    model::{RpcHeader, RpcNode, User},
    ports::{RpcNodeProbe, RpcNodeStore},
};

pub(crate) const NO_SECRETS_KEY: &str =
    "headers carry secrets, set RPC_SECRETS_KEY on the server so they can be stored encrypted";
const MAX_URL_CHARS: usize = 2048;
const MAX_HEADERS: usize = 16;
const MAX_HEADER_NAME_CHARS: usize = 64;
const MAX_HEADER_VALUE_CHARS: usize = 4096;

pub struct HeaderEdit {
    pub name: String,
    pub value: Option<String>,
}

#[derive(Default)]
pub struct RpcNodeEdit {
    pub url: Option<String>,
    pub headers: Option<Vec<HeaderEdit>>,
    pub enabled: Option<bool>,
}

pub(crate) fn clean_url(url: &str) -> Result<&str, AccountError> {
    let url = url.trim();
    if url.is_empty() {
        return Err(AccountError::invalid("url must not be empty"));
    }
    if url.chars().count() > MAX_URL_CHARS {
        return Err(AccountError::invalid(format!(
            "url must be at most {MAX_URL_CHARS} characters"
        )));
    }
    Ok(url)
}

pub(crate) fn clean_headers(headers: Vec<RpcHeader>) -> Result<Vec<RpcHeader>, AccountError> {
    if headers.len() > MAX_HEADERS {
        return Err(AccountError::invalid(format!(
            "at most {MAX_HEADERS} headers per node"
        )));
    }
    let mut seen: Vec<String> = Vec::new();
    let mut clean = Vec::with_capacity(headers.len());
    for header in headers {
        let name = header.name.trim().to_owned();
        let value = header.value.trim().to_owned();
        if name.is_empty() {
            return Err(AccountError::invalid("a header needs a name"));
        }
        if name.chars().count() > MAX_HEADER_NAME_CHARS {
            return Err(AccountError::invalid(format!(
                "a header name must be at most {MAX_HEADER_NAME_CHARS} characters"
            )));
        }
        if value.is_empty() {
            return Err(AccountError::invalid(format!(
                "the header {name} needs a value"
            )));
        }
        if value.chars().count() > MAX_HEADER_VALUE_CHARS {
            return Err(AccountError::invalid(format!(
                "the value of {name} must be at most {MAX_HEADER_VALUE_CHARS} characters"
            )));
        }
        let lower = name.to_ascii_lowercase();
        if seen.contains(&lower) {
            return Err(AccountError::invalid(format!(
                "the header {name} is repeated"
            )));
        }
        seen.push(lower);
        clean.push(RpcHeader { name, value });
    }
    Ok(clean)
}

pub(crate) fn merge_headers(
    kept: &[RpcHeader],
    edits: Vec<HeaderEdit>,
) -> Result<Vec<RpcHeader>, AccountError> {
    let mut headers = Vec::with_capacity(edits.len());
    for edited in edits {
        let value = match edited.value.filter(|value| !value.trim().is_empty()) {
            Some(value) => value,
            None => kept
                .iter()
                .find(|header| header.name.eq_ignore_ascii_case(edited.name.trim()))
                .map(|header| header.value.clone())
                .ok_or_else(|| {
                    AccountError::invalid(format!(
                        "the header {} needs a value",
                        edited.name.trim()
                    ))
                })?,
        };
        headers.push(RpcHeader {
            name: edited.name,
            value,
        });
    }
    clean_headers(headers)
}

pub struct RpcNodeService {
    nodes: Arc<dyn RpcNodeStore>,
    probe: Arc<dyn RpcNodeProbe>,
    max_per_chain: usize,
}

impl RpcNodeService {
    pub fn new(
        nodes: Arc<dyn RpcNodeStore>,
        probe: Arc<dyn RpcNodeProbe>,
        max_per_chain: usize,
    ) -> Self {
        Self {
            nodes,
            probe,
            max_per_chain,
        }
    }

    pub fn encrypts(&self) -> bool {
        self.nodes.encrypts()
    }

    fn require_sealing(&self, headers: &[RpcHeader]) -> Result<(), AccountError> {
        if headers.is_empty() || self.nodes.encrypts() {
            Ok(())
        } else {
            Err(AccountError::invalid(NO_SECRETS_KEY))
        }
    }

    pub fn max_per_chain(&self) -> usize {
        self.max_per_chain
    }

    pub async fn list(
        &self,
        actor: &User,
        chain_id: Option<u64>,
    ) -> Result<Vec<RpcNode>, AccountError> {
        Ok(self.nodes.list(actor.id, chain_id).await?)
    }

    pub async fn by_chain(
        &self,
        actor: &User,
    ) -> Result<BTreeMap<u64, Vec<RpcNode>>, AccountError> {
        let mut found: BTreeMap<u64, Vec<RpcNode>> = BTreeMap::new();
        for node in self.nodes.list(actor.id, None).await? {
            found.entry(node.chain_id).or_default().push(node);
        }
        Ok(found)
    }

    pub async fn add(
        &self,
        actor: &User,
        chain_id: u64,
        url: &str,
        headers: Vec<RpcHeader>,
    ) -> Result<RpcNode, AccountError> {
        let url = clean_url(url)?;
        let headers = clean_headers(headers)?;
        self.require_sealing(&headers)?;

        let held = self.nodes.list(actor.id, Some(chain_id)).await?.len();
        if held >= self.max_per_chain {
            return Err(AccountError::invalid(format!(
                "at most {} own nodes per chain",
                self.max_per_chain
            )));
        }

        let url = self
            .probe
            .probe(chain_id, url, &headers)
            .await
            .map_err(AccountError::Invalid)?;

        let node = RpcNode {
            id: RpcNodeId::new(),
            user_id: actor.id,
            chain_id,
            url,
            headers,
            enabled: true,
            created_at: OffsetDateTime::now_utc(),
        };
        self.nodes.insert(&node).await?;
        Ok(node)
    }

    pub async fn update(
        &self,
        actor: &User,
        id: RpcNodeId,
        edit: RpcNodeEdit,
    ) -> Result<RpcNode, AccountError> {
        let mut node = self
            .nodes
            .get(id, actor.id)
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

        if self.nodes.update(&node).await? {
            Ok(node)
        } else {
            Err(AccountError::NotFound("rpc node"))
        }
    }

    pub async fn delete(&self, actor: &User, id: RpcNodeId) -> Result<(), AccountError> {
        if self.nodes.delete(id, actor.id).await? {
            Ok(())
        } else {
            Err(AccountError::NotFound("rpc node"))
        }
    }
}

use std::{io, sync::Arc};

use application::account::{
    RpcHeader, RpcNode, RpcNodeStore, SharedRpcNode, SharedRpcStore, StoreError,
};
use domain::account::{RpcNodeId, UserId};
use sqlx::{Row, postgres::PgRow, types::Json};
use uuid::Uuid;

use crate::{
    account::{
        PgAccounts,
        secrets::{SecretBox, is_sealed},
    },
    pg::{QueryExt, ResultExt, RowExt, chain_of, chain_param, column},
};

impl PgAccounts {
    pub fn with_secrets(mut self, secrets: Option<SecretBox>) -> Self {
        self.secrets = secrets.map(Arc::new);
        self
    }

    fn url_context(id: Uuid) -> String {
        format!("rpc:{id}:url")
    }

    fn header_context(id: Uuid, name: &str) -> String {
        format!("rpc:{id}:header:{}", name.to_ascii_lowercase())
    }

    fn seal_url(&self, id: Uuid, url: &str) -> Result<(String, Option<String>), io::Error> {
        match &self.secrets {
            Some(secrets) => Ok((
                secrets.seal(url, &Self::url_context(id))?,
                Some(secrets.fingerprint(url)),
            )),
            None => Ok((url.to_owned(), None)),
        }
    }

    fn open_url(&self, id: Uuid, stored: &str) -> Result<String, io::Error> {
        if !is_sealed(stored) {
            return Ok(stored.to_owned());
        }
        self.secrets
            .as_ref()
            .ok_or_else(|| io::Error::other("RPC_SECRETS_KEY is not set"))?
            .open(stored, &Self::url_context(id))
    }

    fn seal_headers(
        &self,
        id: Uuid,
        headers: &[RpcHeader],
    ) -> Result<Json<Vec<(String, String)>>, io::Error> {
        if headers.is_empty() {
            return Ok(Json(Vec::new()));
        }
        let secrets = self
            .secrets
            .as_ref()
            .ok_or_else(|| io::Error::other("RPC_SECRETS_KEY is not set"))?;
        headers
            .iter()
            .map(|header| {
                Ok((
                    header.name.clone(),
                    secrets.seal(&header.value, &Self::header_context(id, &header.name))?,
                ))
            })
            .collect::<Result<Vec<_>, io::Error>>()
            .map(Json)
    }

    fn open_headers(&self, id: Uuid, row: &PgRow) -> Result<Vec<RpcHeader>, io::Error> {
        let stored: Json<Vec<(String, String)>> = row.got("headers")?;
        if stored.0.is_empty() {
            return Ok(Vec::new());
        }
        let secrets = self
            .secrets
            .as_ref()
            .ok_or_else(|| io::Error::other("RPC_SECRETS_KEY is not set"))?;
        stored
            .0
            .into_iter()
            .map(|(name, sealed)| {
                let value = secrets.open(&sealed, &Self::header_context(id, &name))?;
                Ok(RpcHeader { name, value })
            })
            .collect()
    }

    fn rpc_node(&self, row: &PgRow) -> Result<RpcNode, io::Error> {
        let id: Uuid = row.got("id")?;
        let stored: String = row.got("url")?;
        Ok(RpcNode {
            id: RpcNodeId::from_uuid(id),
            user_id: UserId::from_uuid(row.got("user_id")?),
            chain_id: chain_of(row, "chain_id")?,
            url: self.open_url(id, &stored)?,
            headers: self.open_headers(id, row)?,
            enabled: row.got("enabled")?,
            created_at: row.got("created_at")?,
        })
    }

    fn shared_rpc_node(&self, row: &PgRow) -> Result<SharedRpcNode, io::Error> {
        let id: Uuid = row.got("id")?;
        let stored: String = row.got("url")?;
        Ok(SharedRpcNode {
            id: RpcNodeId::from_uuid(id),
            chain_id: chain_of(row, "chain_id")?,
            url: self.open_url(id, &stored)?,
            headers: self.open_headers(id, row)?,
            enabled: row.got("enabled")?,
            source: row.got("source")?,
            created_at: row.got("created_at")?,
        })
    }

    fn readable<T>(
        &self,
        rows: &[PgRow],
        read: impl Fn(&Self, &PgRow) -> Result<T, io::Error>,
    ) -> Vec<T> {
        rows.iter()
            .filter_map(|row| match read(self, row) {
                Ok(node) => Some(node),
                Err(error) => {
                    let id = row.try_get::<Uuid, _>("id").map(|id| id.to_string());
                    tracing::warn!(
                        "skipping the stored rpc node {}: {error}",
                        id.as_deref().unwrap_or("?")
                    );
                    None
                }
            })
            .collect()
    }

    pub async fn seal_existing(&self) -> Result<usize, io::Error> {
        let Some(secrets) = &self.secrets else {
            return Ok(0);
        };
        let mut sealed = 0;
        const TABLES: [(&str, &str, &str); 2] = [
            (
                "select id, url from rpc_nodes where url not like 'v1:%'",
                "update rpc_nodes set url = $2, url_hash = $3 where id = $1",
                "rpc_nodes",
            ),
            (
                "select id, url from shared_rpc_nodes where url not like 'v1:%'",
                "update shared_rpc_nodes set url = $2, url_hash = $3 where id = $1",
                "shared_rpc_nodes",
            ),
        ];
        for (select, update, _) in TABLES {
            let rows = sqlx::query(select).fetch_all(&self.pool).await.pg()?;
            for row in rows {
                let id: Uuid = row.got("id")?;
                let url: String = row.got("url")?;
                sqlx::query(update)
                    .bind(id)
                    .bind(secrets.seal(&url, &Self::url_context(id))?)
                    .bind(secrets.fingerprint(&url))
                    .run(&self.pool)
                    .await?;
                sealed += 1;
            }
        }
        Ok(sealed)
    }
}

#[async_trait::async_trait]
impl RpcNodeStore for PgAccounts {
    fn encrypts(&self) -> bool {
        self.secrets.is_some()
    }

    async fn list(&self, user: UserId, chain_id: Option<u64>) -> Result<Vec<RpcNode>, io::Error> {
        let chain = chain_id.map(chain_param).transpose()?;
        let rows = sqlx::query(
            "select id, user_id, chain_id, url, headers, enabled, created_at from rpc_nodes \
             where user_id = $1 and ($2::bigint is null or chain_id = $2) \
             order by chain_id, created_at",
        )
        .bind(user.uuid())
        .bind(chain)
        .fetch_all(&self.pool)
        .await
        .pg()?;
        Ok(self.readable(&rows, Self::rpc_node))
    }

    async fn get(&self, id: RpcNodeId, user: UserId) -> Result<Option<RpcNode>, io::Error> {
        sqlx::query(
            "select id, user_id, chain_id, url, headers, enabled, created_at from rpc_nodes \
             where id = $1 and user_id = $2",
        )
        .bind(id.uuid())
        .bind(user.uuid())
        .fetch_row(&self.pool, |row| self.rpc_node(row))
        .await
    }

    async fn update(&self, node: &RpcNode) -> Result<bool, StoreError> {
        let id = node.id.uuid();
        let (url, hash) = self.seal_url(id, &node.url)?;
        let updated = sqlx::query(
            "update rpc_nodes set url = $3, url_hash = $4, headers = $5, enabled = $6 \
             where id = $1 and user_id = $2",
        )
        .bind(id)
        .bind(node.user_id.uuid())
        .bind(url)
        .bind(hash)
        .bind(self.seal_headers(id, &node.headers)?)
        .bind(node.enabled)
        .run_unique(&self.pool, "you already have this node on that chain")
        .await?;
        Ok(updated > 0)
    }

    async fn insert(&self, node: &RpcNode) -> Result<(), StoreError> {
        let id = node.id.uuid();
        let (url, hash) = self.seal_url(id, &node.url)?;
        sqlx::query(
            "insert into rpc_nodes (id, user_id, chain_id, url, url_hash, headers, enabled, created_at) \
             values ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(id)
        .bind(node.user_id.uuid())
        .bind(chain_param(node.chain_id)?)
        .bind(url)
        .bind(hash)
        .bind(self.seal_headers(id, &node.headers)?)
        .bind(node.enabled)
        .bind(node.created_at)
        .run_unique(&self.pool, "you already have this node on that chain")
        .await?;
        Ok(())
    }

    async fn delete(&self, id: RpcNodeId, user: UserId) -> Result<bool, io::Error> {
        let deleted = sqlx::query("delete from rpc_nodes where id = $1 and user_id = $2")
            .bind(id.uuid())
            .bind(user.uuid())
            .run(&self.pool)
            .await?;
        Ok(deleted > 0)
    }
}

#[async_trait::async_trait]
impl SharedRpcStore for PgAccounts {
    fn encrypts(&self) -> bool {
        self.secrets.is_some()
    }

    async fn list(&self, chain_id: Option<u64>) -> Result<Vec<SharedRpcNode>, io::Error> {
        let chain = chain_id.map(chain_param).transpose()?;
        let rows = sqlx::query(
            "select id, chain_id, url, headers, enabled, source, created_at from shared_rpc_nodes \
             where ($1::bigint is null or chain_id = $1) order by chain_id, created_at, id",
        )
        .bind(chain)
        .fetch_all(&self.pool)
        .await
        .pg()?;
        Ok(self.readable(&rows, Self::shared_rpc_node))
    }

    async fn get(&self, id: RpcNodeId) -> Result<Option<SharedRpcNode>, io::Error> {
        sqlx::query(
            "select id, chain_id, url, headers, enabled, source, created_at from shared_rpc_nodes \
             where id = $1",
        )
        .bind(id.uuid())
        .fetch_row(&self.pool, |row| self.shared_rpc_node(row))
        .await
    }

    async fn insert(&self, node: &SharedRpcNode) -> Result<(), StoreError> {
        let id = node.id.uuid();
        let (url, hash) = self.seal_url(id, &node.url)?;
        sqlx::query(
            "insert into shared_rpc_nodes \
             (id, chain_id, url, url_hash, headers, enabled, source, created_at) \
             values ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(id)
        .bind(chain_param(node.chain_id)?)
        .bind(url)
        .bind(hash)
        .bind(self.seal_headers(id, &node.headers)?)
        .bind(node.enabled)
        .bind(&node.source)
        .bind(node.created_at)
        .run_unique(&self.pool, "the pool already has this node on that chain")
        .await?;
        Ok(())
    }

    async fn insert_new(&self, nodes: &[SharedRpcNode]) -> Result<usize, io::Error> {
        if nodes.is_empty() {
            return Ok(0);
        }
        let mut chains = Vec::with_capacity(nodes.len());
        let mut urls = Vec::with_capacity(nodes.len());
        let mut hashes = Vec::with_capacity(nodes.len());
        let mut headers = Vec::with_capacity(nodes.len());
        for node in nodes {
            let id = node.id.uuid();
            let (url, hash) = self.seal_url(id, &node.url)?;
            chains.push(chain_param(node.chain_id)?);
            urls.push(url);
            hashes.push(hash);
            headers.push(self.seal_headers(id, &node.headers)?);
        }
        let stored = sqlx::query(
            "insert into shared_rpc_nodes \
             (id, chain_id, url, url_hash, headers, enabled, source, created_at) \
             select * from unnest($1::uuid[], $2::bigint[], $3::text[], $4::text[], $5::jsonb[], \
             $6::boolean[], $7::text[], $8::timestamptz[]) on conflict do nothing",
        )
        .bind(column(nodes, |node| node.id.uuid()))
        .bind(chains)
        .bind(urls)
        .bind(hashes)
        .bind(headers)
        .bind(column(nodes, |node| node.enabled))
        .bind(column(nodes, |node| node.source.clone()))
        .bind(column(nodes, |node| node.created_at))
        .run(&self.pool)
        .await?;
        Ok(usize::try_from(stored).unwrap_or(usize::MAX))
    }

    async fn update(&self, node: &SharedRpcNode) -> Result<bool, StoreError> {
        let id = node.id.uuid();
        let (url, hash) = self.seal_url(id, &node.url)?;
        let updated = sqlx::query(
            "update shared_rpc_nodes set url = $2, url_hash = $3, headers = $4, enabled = $5 \
             where id = $1",
        )
        .bind(id)
        .bind(url)
        .bind(hash)
        .bind(self.seal_headers(id, &node.headers)?)
        .bind(node.enabled)
        .run_unique(&self.pool, "the pool already has this node on that chain")
        .await?;
        Ok(updated > 0)
    }

    async fn discovered(&self) -> Result<Vec<u64>, io::Error> {
        sqlx::query("select chain_id from rpc_discovered")
            .fetch_rows(&self.pool, |row| chain_of(row, "chain_id"))
            .await
    }

    async fn mark_discovered(&self, chain_id: u64) -> Result<(), io::Error> {
        sqlx::query(
            "insert into rpc_discovered (chain_id, discovered_at) values ($1, now()) \
             on conflict (chain_id) do nothing",
        )
        .bind(chain_param(chain_id)?)
        .run(&self.pool)
        .await?;
        Ok(())
    }

    async fn delete(&self, id: RpcNodeId) -> Result<Option<u64>, io::Error> {
        sqlx::query("delete from shared_rpc_nodes where id = $1 returning chain_id")
            .bind(id.uuid())
            .fetch_row(&self.pool, |row| chain_of(row, "chain_id"))
            .await
    }
}

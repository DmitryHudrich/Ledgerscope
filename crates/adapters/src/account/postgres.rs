pub(crate) mod canvases;
mod labels;
mod rpc_nodes;
mod sessions;
mod teams;
pub(crate) mod users;

use std::{io, sync::Arc, time::Duration};

use sqlx::{AssertSqlSafe, PgPool, Postgres, Transaction, postgres::PgPoolOptions};
use uuid::Uuid;

use crate::{
    account::secrets::SecretBox,
    pg::{QueryExt, ResultExt},
};

fn purge_statements(layer: &str) -> [String; 9] {
    let entities = format!("select id from registry_entities where {layer} = $1");
    let clusters = format!("select id from registry_clusters where {layer} = $1");
    let fields = format!("select id from identity_fields where {layer} = $1");
    [
        format!("delete from identity_claims where {layer} = $1"),
        format!(
            "delete from identity_facts where {layer} = $1 or entity_id in ({entities}) \
             or field_id in ({fields})"
        ),
        format!("delete from identity_relations where {layer} = $1"),
        format!(
            "delete from registry_attributions where {layer} = $1 or entity_id in ({entities}) \
             or cluster_id in ({clusters})"
        ),
        format!(
            "delete from registry_cluster_members where scope = $1 or cluster_id in ({clusters})"
        ),
        format!("delete from registry_clusters where {layer} = $1"),
        format!("delete from registry_entities where {layer} = $1"),
        format!("delete from registry_operations where {layer} = $1"),
        format!("delete from identity_fields where {layer} = $1"),
    ]
}

pub(crate) async fn purge_layer(
    tx: &mut Transaction<'static, Postgres>,
    layer: &'static str,
    id: Uuid,
) -> Result<(), io::Error> {
    for statement in purge_statements(layer) {
        sqlx::query(AssertSqlSafe(statement))
            .bind(id)
            .run(&mut **tx)
            .await?;
    }
    Ok(())
}

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

#[derive(Clone)]
pub struct PgAccounts {
    pool: PgPool,
    secrets: Option<Arc<SecretBox>>,
}

impl PgAccounts {
    pub async fn connect(url: &str, max_connections: u32) -> Result<Self, io::Error> {
        let pool = PgPoolOptions::new()
            .max_connections(max_connections)
            .acquire_timeout(Duration::from_secs(5))
            .connect(url)
            .await
            .pg()?;
        Ok(Self {
            pool,
            secrets: None,
        })
    }

    pub async fn migrate(&self) -> Result<(), io::Error> {
        MIGRATOR
            .run(&self.pool)
            .await
            .map_err(|error| io::Error::other(format!("postgres migrations failed: {error}")))
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    async fn begin(&self) -> Result<Transaction<'static, Postgres>, io::Error> {
        self.pool.begin().await.pg()
    }
}

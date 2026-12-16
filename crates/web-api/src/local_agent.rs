use std::{
    io::Write,
    net::SocketAddr,
    path::{Path, PathBuf},
};

use anyhow::Context;
use domain::{eth::SourceKind, registry::KeyScope};

use crate::{config::LocalAgentConfig, state::AppState};

const KEY_NAME: &str = "local-agent";

pub async fn provision(state: &AppState, config: &LocalAgentConfig, bound: SocketAddr) {
    if !config.enabled {
        return;
    }
    if !bound.ip().is_loopback() {
        tracing::info!("local agent key skipped: the api listens on {bound}, not only on loopback");
        return;
    }
    let Some(accounts) = state.accounts() else {
        return;
    };
    let path = PathBuf::from(&config.key_file);
    let result = async {
        let user = accounts
            .auth
            .ensure_user(&config.email, &config.name)
            .await
            .context("cannot create the local agent user")?;
        let minted = accounts
            .api_keys
            .rotate(&user, KEY_NAME, KeyScope::Write, SourceKind::Agent)
            .await
            .context("cannot mint the local agent key")?;
        write_secret(&path, &minted.token)?;
        anyhow::Ok(())
    }
    .await;
    match result {
        Ok(()) => tracing::info!(
            "local agent key for {} written to {}",
            config.email,
            path.display()
        ),
        Err(error) => tracing::warn!("local agent key not provisioned: {error:#}"),
    }
}

fn write_secret(path: &Path, token: &str) -> anyhow::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    let staging = path.with_extension("tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&staging)
        .with_context(|| format!("cannot write {}", staging.display()))?;
    file.write_all(token.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&staging, path).with_context(|| format!("cannot write {}", path.display()))?;
    Ok(())
}

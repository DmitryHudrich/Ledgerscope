use std::{
    collections::HashMap,
    io,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use alloy_primitives::TxHash;

use domain::chain::CrossingId;

use super::{Hunt, Side};

const SETTLED_SECS: u64 = 20 * 60;
const MISSED_FOR: Duration = Duration::from_secs(3_600);
const MOST_KEPT: usize = 50_000;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct CrossingKey {
    pub order: CrossingId,
    pub side: Side,
    pub chain: u64,
}

#[async_trait::async_trait]
pub trait CrossingStore: Send + Sync {
    async fn known(&self, key: &CrossingKey) -> Result<Option<TxHash>, io::Error>;

    async fn remember(&self, key: &CrossingKey, tx: &TxHash) -> Result<(), io::Error>;
}

#[derive(Default)]
pub struct CrossingMemory {
    store: Option<Arc<dyn CrossingStore>>,
    linked: Mutex<HashMap<CrossingKey, TxHash>>,
    missed: Mutex<HashMap<(CrossingKey, usize), Instant>>,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |passed| passed.as_secs())
}

pub fn settled(time: u64) -> bool {
    time.saturating_add(SETTLED_SECS) < now()
}

impl CrossingMemory {
    pub fn new(store: Option<Arc<dyn CrossingStore>>) -> Self {
        Self {
            store,
            ..Self::default()
        }
    }

    pub async fn linked(&self, key: &CrossingKey) -> Option<TxHash> {
        let known = self
            .linked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(key)
            .copied();
        if known.is_some() {
            return known;
        }
        match self.store.as_ref()?.known(key).await {
            Ok(found) => found,
            Err(error) => {
                tracing::warn!("a kept bridge crossing was not read: {error}");
                None
            }
        }
    }

    pub async fn link(&self, key: CrossingKey, tx: TxHash, time: u64) {
        if !settled(time) {
            return;
        }
        {
            let mut linked = self.linked.lock().unwrap_or_else(PoisonError::into_inner);
            if linked.len() >= MOST_KEPT {
                linked.clear();
            }
            if linked.insert(key, tx) == Some(tx) {
                return;
            }
        }
        if let Some(store) = &self.store
            && let Err(error) = store.remember(&key, &tx).await
        {
            tracing::warn!("a bridge crossing was not kept: {error}");
        }
    }

    pub fn missed(&self, key: CrossingKey, finders: usize) -> bool {
        self.missed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&(key, finders))
            .is_some_and(|at| at.elapsed() < MISSED_FOR)
    }

    pub fn miss(&self, key: CrossingKey, finders: usize, hunt: &Hunt) {
        if !settled(hunt.to) {
            return;
        }
        let mut missed = self.missed.lock().unwrap_or_else(PoisonError::into_inner);
        if missed.len() >= MOST_KEPT {
            missed.clear();
        }
        missed.insert((key, finders), Instant::now());
    }
}

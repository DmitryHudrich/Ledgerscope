use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError, RwLock},
    time::{Duration, Instant},
};

use alloy_primitives::TxHash;
use domain::eth::NativeMove;
use tokio::sync::Semaphore;

use crate::eth::ports::{EthRpcSource, NativeMoveRepository};

const RETRY_AFTER: Duration = Duration::from_secs(60);
const MAX_FAILURES_IN_A_ROW: u32 = 5;
const MAX_WAIT: Duration = Duration::from_secs(20);
const MAX_IN_FLIGHT: usize = 4;
const MAX_REMEMBERED: usize = 50_000;

enum Entry {
    Known(Arc<Vec<NativeMove>>),
    Absent(Instant),
}

#[derive(Default)]
struct Refusals {
    in_a_row: u32,
    last: Option<Instant>,
    paused_until: Option<Instant>,
}

pub struct NativeMoves {
    rpc: Arc<dyn EthRpcSource>,
    repository: Option<Arc<dyn NativeMoveRepository>>,
    known: RwLock<HashMap<TxHash, Entry>>,
    refusals: Mutex<Refusals>,
    turns: Semaphore,
}

impl NativeMoves {
    pub fn new(
        rpc: Arc<dyn EthRpcSource>,
        repository: Option<Arc<dyn NativeMoveRepository>>,
    ) -> Self {
        Self {
            rpc,
            repository,
            known: RwLock::new(HashMap::new()),
            refusals: Mutex::new(Refusals::default()),
            turns: Semaphore::new(MAX_IN_FLIGHT),
        }
    }

    fn remember(&self, tx: TxHash, entry: Entry) {
        let mut known = self.known.write().unwrap_or_else(PoisonError::into_inner);
        if known.len() >= MAX_REMEMBERED {
            known.clear();
        }
        known.insert(tx, entry);
    }

    fn paused(&self) -> bool {
        self.refusals
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .paused_until
            .is_some_and(|until| until > Instant::now())
    }

    fn answered(&self) {
        *self.refusals.lock().unwrap_or_else(PoisonError::into_inner) = Refusals::default();
    }

    fn refused(&self, asked: Instant) {
        let mut refusals = self.refusals.lock().unwrap_or_else(PoisonError::into_inner);
        if refusals.last.is_some_and(|last| asked < last) {
            return;
        }
        refusals.last = Some(Instant::now());
        refusals.in_a_row += 1;
        if refusals.in_a_row >= MAX_FAILURES_IN_A_ROW {
            refusals.in_a_row = 0;
            refusals.paused_until = Some(Instant::now() + RETRY_AFTER);
            tracing::warn!(
                "no node gives inner transfers, they stay unknown for {}s",
                RETRY_AFTER.as_secs()
            );
        }
    }

    pub async fn of(&self, tx: &TxHash) -> Option<Arc<Vec<NativeMove>>> {
        if let Some(entry) = self
            .known
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(tx)
        {
            match entry {
                Entry::Known(moves) => return Some(moves.clone()),
                Entry::Absent(until) if *until > Instant::now() => return None,
                Entry::Absent(_) => {}
            }
        }

        if let Some(repository) = &self.repository {
            match repository.native_moves(tx).await {
                Ok(Some(moves)) => {
                    let moves = Arc::new(moves);
                    self.remember(*tx, Entry::Known(moves.clone()));
                    return Some(moves);
                }
                Ok(None) => {}
                Err(error) => tracing::warn!("storage did not give the inner moves: {error}"),
            }
        }

        let _turn = self.turns.acquire().await.ok()?;
        if self.paused() {
            return None;
        }

        let asked = Instant::now();
        let answer = tokio::time::timeout(MAX_WAIT, self.rpc.native_moves(tx)).await;
        match answer {
            Ok(Ok(Some(moves))) => {
                self.answered();
                if let Some(repository) = &self.repository
                    && let Err(error) = repository.remember_native_moves(tx, &moves).await
                {
                    tracing::warn!("could not write the inner moves of {tx} down: {error}");
                }
                let moves = Arc::new(moves);
                self.remember(*tx, Entry::Known(moves.clone()));
                return Some(moves);
            }
            Ok(Ok(None)) => {
                self.remember(*tx, Entry::Absent(Instant::now() + RETRY_AFTER));
            }
            Ok(Err(error)) => {
                tracing::debug!("the node did not give the inner moves of {tx}: {error}");
                self.refused(asked);
            }
            Err(_) => {
                tracing::debug!("the node took too long to give the inner moves of {tx}");
                self.refused(asked);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use alloy_primitives::{Bytes, U256};
    use domain::eth::{BlockRef, EthAddress, EthReceipt};

    use super::*;

    struct Node {
        works: bool,
        asked: AtomicUsize,
    }

    #[async_trait::async_trait]
    impl EthRpcSource for Node {
        async fn head_block(&self) -> Result<u64, io::Error> {
            Ok(0)
        }

        async fn call(
            &self,
            _to: &EthAddress,
            _data: &[u8],
            _block: BlockRef,
        ) -> Result<Bytes, io::Error> {
            Ok(Bytes::new())
        }

        async fn code(&self, _address: &EthAddress, _block: BlockRef) -> Result<Bytes, io::Error> {
            Ok(Bytes::new())
        }

        async fn receipt(&self, _tx: &TxHash) -> Result<Option<EthReceipt>, io::Error> {
            Ok(None)
        }

        async fn native_moves(&self, _tx: &TxHash) -> Result<Option<Vec<NativeMove>>, io::Error> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            if !self.works {
                return Err(io::Error::other("the method does not exist"));
            }
            Ok(Some(vec![NativeMove {
                from: EthAddress::ZERO,
                to: EthAddress::ZERO,
                amount: U256::from(1),
            }]))
        }
    }

    fn node(works: bool) -> Arc<Node> {
        Arc::new(Node {
            works,
            asked: AtomicUsize::new(0),
        })
    }

    #[tokio::test]
    async fn a_known_answer_is_not_asked_for_again() {
        let node = node(true);
        let moves = NativeMoves::new(node.clone(), None);
        let tx = TxHash::with_last_byte(1);
        assert_eq!(moves.of(&tx).await.map(|found| found.len()), Some(1));
        assert!(moves.of(&tx).await.is_some());
        assert_eq!(node.asked.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn nodes_without_traces_are_left_alone_for_a_while() {
        let node = node(false);
        let moves = NativeMoves::new(node.clone(), None);
        for byte in 0..40 {
            assert!(moves.of(&TxHash::with_last_byte(byte)).await.is_none());
        }
        assert_eq!(node.asked.load(Ordering::SeqCst), 5);
    }

    #[test]
    fn refusals_of_one_moment_count_once() {
        let node = Arc::new(Node {
            works: false,
            asked: AtomicUsize::new(0),
        });
        let moves = NativeMoves::new(node, None);
        let asked = Instant::now();
        for _ in 0..MAX_FAILURES_IN_A_ROW * 2 {
            moves.refused(asked);
        }
        assert!(!moves.paused());
        for _ in 0..MAX_FAILURES_IN_A_ROW {
            moves.refused(Instant::now());
        }
        assert!(moves.paused());
    }
}

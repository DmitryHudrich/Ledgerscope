use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError, RwLock},
    time::{Duration, Instant},
};

use alloy_primitives::TxHash;
use domain::eth::NativeMove;
use tokio::sync::Semaphore;

use crate::eth::ports::{BlockMoves, EthRpcSource, NativeMoveRepository};

const RETRY_AFTER: Duration = Duration::from_secs(60);
const MAX_FAILURES_IN_A_ROW: u32 = 5;
const MAX_WAIT: Duration = Duration::from_secs(20);
const MAX_IN_FLIGHT: usize = 4;
const MAX_REMEMBERED: usize = 50_000;

type Gate = Arc<tokio::sync::Mutex<Option<Instant>>>;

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
    gates: Mutex<HashMap<u64, Gate>>,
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
            gates: Mutex::new(HashMap::new()),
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

    fn gate_of(&self, block: u64) -> Gate {
        let mut gates = self.gates.lock().unwrap_or_else(PoisonError::into_inner);
        gates.retain(|_, gate| Arc::strong_count(gate) > 1);
        gates.entry(block).or_default().clone()
    }

    async fn ask(&self, tx: &TxHash, block: u64) -> std::io::Result<Option<Vec<BlockMoves>>> {
        if self.rpc.tells_moves_by_block() {
            return self.rpc.native_moves_of_block(block).await;
        }
        let moves = self.rpc.native_moves(tx).await?;
        Ok(moves.map(|moves| vec![(*tx, moves)]))
    }

    pub async fn of(&self, tx: &TxHash, block: u64) -> Option<Arc<Vec<NativeMove>>> {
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

        let arrived = Instant::now();
        let gate = self.rpc.tells_moves_by_block().then(|| self.gate_of(block));
        let mut failed = match &gate {
            Some(gate) => Some(gate.lock().await),
            None => None,
        };
        if failed
            .as_ref()
            .and_then(|failed| **failed)
            .is_some_and(|at| at >= arrived)
        {
            return None;
        }
        if let Some(Entry::Known(moves)) = self
            .known
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(tx)
        {
            return Some(moves.clone());
        }

        let _turn = self.turns.acquire().await.ok()?;
        if self.paused() {
            return None;
        }

        let asked = Instant::now();
        let answer = tokio::time::timeout(MAX_WAIT, self.ask(tx, block)).await;
        match answer {
            Ok(Ok(Some(found))) => {
                self.answered();
                if let Some(repository) = &self.repository
                    && let Err(error) = repository.remember_block_moves(&found).await
                {
                    tracing::warn!(
                        "could not write the inner moves of block {block} down: {error}"
                    );
                }
                let mut wanted = None;
                for (hash, moves) in found {
                    let moves = Arc::new(moves);
                    if hash == *tx {
                        wanted = Some(moves.clone());
                    }
                    self.remember(hash, Entry::Known(moves));
                }
                if wanted.is_none() {
                    self.remember(*tx, Entry::Absent(Instant::now() + RETRY_AFTER));
                }
                return wanted;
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
        if let Some(failed) = failed.as_mut() {
            **failed = Some(Instant::now());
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
        by_block: bool,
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

        fn tells_moves_by_block(&self) -> bool {
            self.by_block
        }

        async fn native_moves_of_block(
            &self,
            _block: u64,
        ) -> Result<Option<Vec<BlockMoves>>, io::Error> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(20)).await;
            if !self.works {
                return Err(io::Error::other("busy"));
            }
            Ok(Some(
                (0..30)
                    .map(|byte| (TxHash::with_last_byte(byte), Vec::new()))
                    .collect(),
            ))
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
            by_block: false,
            asked: AtomicUsize::new(0),
        })
    }

    #[tokio::test]
    async fn a_known_answer_is_not_asked_for_again() {
        let node = node(true);
        let moves = NativeMoves::new(node.clone(), None);
        let tx = TxHash::with_last_byte(1);
        assert_eq!(moves.of(&tx, 1).await.map(|found| found.len()), Some(1));
        assert!(moves.of(&tx, 1).await.is_some());
        assert_eq!(node.asked.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn nodes_without_traces_are_left_alone_for_a_while() {
        let node = node(false);
        let moves = NativeMoves::new(node.clone(), None);
        for byte in 0..40 {
            assert!(moves.of(&TxHash::with_last_byte(byte), 1).await.is_none());
        }
        assert_eq!(node.asked.load(Ordering::SeqCst), 5);
    }

    #[test]
    fn refusals_of_one_moment_count_once() {
        let node = Arc::new(Node {
            works: false,
            by_block: false,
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

    #[tokio::test]
    async fn a_block_is_asked_about_once_for_all_its_transactions() {
        for works in [true, false] {
            let node = Arc::new(Node {
                works,
                by_block: true,
                asked: AtomicUsize::new(0),
            });
            let moves = NativeMoves::new(node.clone(), None);
            let hashes: Vec<TxHash> = (0..30).map(TxHash::with_last_byte).collect();
            let found = futures::future::join_all(hashes.iter().map(|tx| moves.of(tx, 7))).await;
            assert!(found.iter().all(|moves| moves.is_some() == works));
            assert_eq!(node.asked.load(Ordering::SeqCst), 1);
        }
    }
}

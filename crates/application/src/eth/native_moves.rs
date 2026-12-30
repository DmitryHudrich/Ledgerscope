use std::{
    collections::HashMap,
    io,
    sync::{Arc, Mutex, PoisonError, RwLock},
    time::{Duration, Instant},
};

use alloy_primitives::TxHash;
use domain::eth::{SourceKind, TagSource};
use tokio::sync::Semaphore;

use crate::eth::ports::{
    BlockMoves, EthRpcSource, FoundMoves, NativeMoveRepository, NativeMoveSource, SourcedMoves,
};

const NODE_SOURCE: &str = "node";
const RETRY_AFTER: Duration = Duration::from_secs(60);
const MAX_FAILURES_IN_A_ROW: u32 = 5;
const MAX_WAIT: Duration = Duration::from_secs(20);
const MAX_IN_FLIGHT: usize = 4;
const MAX_REMEMBERED: usize = 50_000;

type Gate = Arc<tokio::sync::Mutex<Option<Instant>>>;
type Question = (u64, Option<TxHash>);

pub struct NodeMoves {
    rpc: Arc<dyn EthRpcSource>,
    source: TagSource,
}

impl NodeMoves {
    pub fn new(rpc: Arc<dyn EthRpcSource>, source: TagSource) -> Self {
        Self { rpc, source }
    }
}

#[async_trait::async_trait]
impl NativeMoveSource for NodeMoves {
    fn source(&self) -> TagSource {
        self.source.clone()
    }

    fn by_block(&self) -> bool {
        self.rpc.tells_moves_by_block()
    }

    async fn moves(&self, tx: &TxHash, block: u64) -> io::Result<Option<Vec<FoundMoves>>> {
        let found = if self.by_block() {
            self.rpc.native_moves_of_block(block).await?
        } else {
            let moves = self.rpc.native_moves(tx).await?;
            moves.map(|moves| vec![(*tx, moves)])
        };
        Ok(found.map(|found| {
            found
                .into_iter()
                .map(|(tx, moves)| FoundMoves {
                    tx,
                    moves,
                    exact: true,
                })
                .collect()
        }))
    }
}

pub struct ToldMoves {
    rpc: Arc<dyn EthRpcSource>,
    source: TagSource,
}

impl ToldMoves {
    pub fn new(rpc: Arc<dyn EthRpcSource>, source: TagSource) -> Self {
        Self { rpc, source }
    }
}

#[async_trait::async_trait]
impl NativeMoveSource for ToldMoves {
    fn source(&self) -> TagSource {
        self.source.clone()
    }

    async fn moves(&self, tx: &TxHash, _block: u64) -> io::Result<Option<Vec<FoundMoves>>> {
        Ok(self.rpc.told_moves(tx).map(|moves| {
            vec![FoundMoves {
                tx: *tx,
                moves,
                exact: true,
            }]
        }))
    }
}

#[derive(Default)]
struct Refusals {
    in_a_row: u32,
    last: Option<Instant>,
    paused_until: Option<Instant>,
}

enum Answer {
    Found(Vec<FoundMoves>),
    Settled,
    Refused,
}

struct Lane {
    source: Arc<dyn NativeMoveSource>,
    refusals: Mutex<Refusals>,
    settled: Mutex<HashMap<Question, Instant>>,
    turns: Semaphore,
    gates: Mutex<HashMap<u64, Gate>>,
}

impl Lane {
    fn new(source: Arc<dyn NativeMoveSource>) -> Self {
        Self {
            source,
            refusals: Mutex::new(Refusals::default()),
            settled: Mutex::new(HashMap::new()),
            turns: Semaphore::new(MAX_IN_FLIGHT),
            gates: Mutex::new(HashMap::new()),
        }
    }

    fn question(&self, tx: &TxHash, block: u64) -> Question {
        (block, (!self.source.by_block()).then_some(*tx))
    }

    fn settled(&self, question: &Question) -> bool {
        self.settled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(question)
            .is_some_and(|until| *until > Instant::now())
    }

    fn settle(&self, question: Question) {
        let mut settled = self.settled.lock().unwrap_or_else(PoisonError::into_inner);
        if settled.len() >= MAX_REMEMBERED {
            settled.clear();
        }
        settled.insert(question, Instant::now() + RETRY_AFTER);
    }

    fn forget(&self) {
        self.settled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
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
                "{} gives no inner transfers, it is left alone for {}s",
                self.source.source().name(),
                RETRY_AFTER.as_secs()
            );
        }
    }

    fn gate_of(&self, block: u64) -> Gate {
        let mut gates = self.gates.lock().unwrap_or_else(PoisonError::into_inner);
        gates.retain(|_, gate| Arc::strong_count(gate) > 1);
        gates.entry(block).or_default().clone()
    }

    async fn ask(&self, tx: &TxHash, block: u64) -> Answer {
        let question = self.question(tx, block);
        let Ok(_turn) = self.turns.acquire().await else {
            return Answer::Refused;
        };
        if self.paused() {
            return Answer::Refused;
        }

        let asked = Instant::now();
        let name = self.source.source();
        let name = name.name();
        match tokio::time::timeout(MAX_WAIT, self.source.moves(tx, block)).await {
            Ok(Ok(found)) => {
                self.answered();
                self.settle(question);
                found.map_or(Answer::Settled, Answer::Found)
            }
            Ok(Err(error)) => {
                tracing::debug!("{name} did not give the inner moves of {tx}: {error}");
                self.refused(asked);
                Answer::Refused
            }
            Err(_) => {
                tracing::debug!("{name} took too long to give the inner moves of {tx}");
                self.refused(asked);
                Answer::Refused
            }
        }
    }
}

pub struct NativeMoves {
    lanes: Vec<Lane>,
    repository: Option<Arc<dyn NativeMoveRepository>>,
    known: RwLock<HashMap<TxHash, Arc<SourcedMoves>>>,
}

impl NativeMoves {
    pub fn new(
        rpc: Arc<dyn EthRpcSource>,
        repository: Option<Arc<dyn NativeMoveRepository>>,
    ) -> Self {
        let source = TagSource::new(SourceKind::Provider, NODE_SOURCE, 1);
        Self::of_sources(vec![Arc::new(NodeMoves::new(rpc, source))], repository)
    }

    pub fn of_sources(
        sources: Vec<Arc<dyn NativeMoveSource>>,
        repository: Option<Arc<dyn NativeMoveRepository>>,
    ) -> Self {
        Self {
            lanes: sources.into_iter().map(Lane::new).collect(),
            repository,
            known: RwLock::new(HashMap::new()),
        }
    }

    fn recall(&self, tx: &TxHash) -> Option<Arc<SourcedMoves>> {
        self.known
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(tx)
            .cloned()
    }

    fn remember(&self, tx: TxHash, moves: Arc<SourcedMoves>) {
        let mut known = self.known.write().unwrap_or_else(PoisonError::into_inner);
        if known.len() >= MAX_REMEMBERED {
            known.clear();
            self.lanes.iter().for_each(Lane::forget);
        }
        known.insert(tx, moves);
    }

    fn hopeless(&self, tx: &TxHash, block: u64) -> bool {
        !self.lanes.is_empty()
            && self
                .lanes
                .iter()
                .all(|lane| lane.settled(&lane.question(tx, block)))
    }

    async fn stored(&self, tx: &TxHash) -> Option<Arc<SourcedMoves>> {
        match self.repository.as_ref()?.native_moves(tx).await {
            Ok(found) => {
                let moves = Arc::new(found?);
                self.remember(*tx, moves.clone());
                Some(moves)
            }
            Err(error) => {
                tracing::warn!("storage did not give the inner moves: {error}");
                None
            }
        }
    }

    async fn keep(&self, found: Vec<FoundMoves>, source: &TagSource) {
        let exact: Vec<BlockMoves> = found
            .into_iter()
            .filter(|found| found.exact)
            .map(|found| (found.tx, found.moves))
            .collect();
        if exact.is_empty() {
            return;
        }
        if let Some(repository) = &self.repository
            && let Err(error) = repository.remember_native_moves(&exact, source).await
        {
            tracing::warn!("could not write the inner moves down: {error}");
        }
        for (tx, moves) in exact {
            let source = source.clone();
            self.remember(tx, Arc::new(SourcedMoves { moves, source }));
        }
    }

    async fn ask_lane(&self, lane: &Lane, tx: &TxHash, block: u64) -> Option<Arc<SourcedMoves>> {
        let arrived = Instant::now();
        let gate = lane.source.by_block().then(|| lane.gate_of(block));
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
        if let Some(moves) = self.recall(tx) {
            return Some(moves);
        }
        if lane.settled(&lane.question(tx, block)) {
            return None;
        }
        match lane.ask(tx, block).await {
            Answer::Found(found) => {
                self.keep(found, &lane.source.source()).await;
                self.recall(tx)
            }
            Answer::Settled => None,
            Answer::Refused => {
                if let Some(failed) = failed.as_mut() {
                    **failed = Some(Instant::now());
                }
                None
            }
        }
    }

    pub async fn of(&self, tx: &TxHash, block: u64) -> Option<Arc<SourcedMoves>> {
        if let Some(moves) = self.recall(tx) {
            return Some(moves);
        }
        if self.hopeless(tx, block) {
            return None;
        }
        if let Some(moves) = self.stored(tx).await {
            return Some(moves);
        }
        for lane in &self.lanes {
            if let Some(moves) = self.ask_lane(lane, tx, block).await {
                return Some(moves);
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
    use domain::eth::{BlockRef, EthAddress, EthReceipt, NativeMove};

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
        assert_eq!(
            moves.of(&tx, 1).await.map(|found| found.moves.len()),
            Some(1)
        );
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
        let moves = &moves.lanes[0];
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

    struct Told {
        name: &'static str,
        answer: Option<Vec<FoundMoves>>,
        by_block: bool,
        asked: AtomicUsize,
    }

    #[async_trait::async_trait]
    impl NativeMoveSource for Told {
        fn source(&self) -> TagSource {
            TagSource::new(SourceKind::Provider, self.name, 1)
        }

        fn by_block(&self) -> bool {
            self.by_block
        }

        async fn moves(&self, _tx: &TxHash, _block: u64) -> io::Result<Option<Vec<FoundMoves>>> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            match &self.answer {
                Some(found) => Ok(Some(found.clone())),
                None => Err(io::Error::other("busy")),
            }
        }
    }

    fn told(name: &'static str, by_block: bool, answer: Option<Vec<FoundMoves>>) -> Arc<Told> {
        Arc::new(Told {
            name,
            answer,
            by_block,
            asked: AtomicUsize::new(0),
        })
    }

    fn found(byte: u8, amount: u64, exact: bool) -> FoundMoves {
        FoundMoves {
            tx: TxHash::with_last_byte(byte),
            moves: vec![NativeMove {
                from: EthAddress::ZERO,
                to: EthAddress::ZERO,
                amount: U256::from(amount),
            }],
            exact,
        }
    }

    #[derive(Default)]
    struct Shelf(Mutex<HashMap<TxHash, SourcedMoves>>);

    #[async_trait::async_trait]
    impl NativeMoveRepository for Shelf {
        async fn native_moves(&self, tx: &TxHash) -> io::Result<Option<SourcedMoves>> {
            Ok(self.0.lock().unwrap().get(tx).cloned())
        }

        async fn remember_native_moves(
            &self,
            found: &[BlockMoves],
            source: &TagSource,
        ) -> io::Result<()> {
            let mut shelf = self.0.lock().unwrap();
            for (tx, moves) in found {
                let (moves, source) = (moves.clone(), source.clone());
                shelf.insert(*tx, SourcedMoves { moves, source });
            }
            Ok(())
        }
    }

    #[tokio::test]
    async fn an_approximate_answer_leaves_the_question_to_the_next_source() {
        let dataset = told(
            "dataset",
            true,
            Some(vec![found(1, 10, true), found(2, 20, false)]),
        );
        let exact = told("exact", false, Some(vec![found(2, 21, true)]));
        let shelf = Arc::new(Shelf::default());
        let moves =
            NativeMoves::of_sources(vec![dataset.clone(), exact.clone()], Some(shelf.clone()));

        let first = moves.of(&TxHash::with_last_byte(1), 7).await.unwrap();
        let second = moves.of(&TxHash::with_last_byte(2), 7).await.unwrap();
        assert_eq!(first.source.name(), "dataset");
        assert_eq!(second.source.name(), "exact");
        assert_eq!(second.moves[0].amount, U256::from(21));
        assert_eq!(dataset.asked.load(Ordering::SeqCst), 1);
        assert_eq!(exact.asked.load(Ordering::SeqCst), 1);

        let later = NativeMoves::of_sources(Vec::new(), Some(shelf));
        let stored = later.of(&TxHash::with_last_byte(2), 7).await;
        assert_eq!(stored, Some(second));
    }

    #[tokio::test]
    async fn an_approximate_answer_alone_stays_unknown() {
        let dataset = told("dataset", true, Some(vec![found(2, 20, false)]));
        let shelf = Arc::new(Shelf::default());
        let moves = NativeMoves::of_sources(vec![dataset.clone()], Some(shelf.clone()));
        for _ in 0..3 {
            assert!(moves.of(&TxHash::with_last_byte(2), 7).await.is_none());
        }
        assert_eq!(dataset.asked.load(Ordering::SeqCst), 1);
        assert!(shelf.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_source_that_refuses_is_paused_alone() {
        let broken = told("broken", false, None);
        let works = told(
            "works",
            false,
            Some((0..40).map(|byte| found(byte, 1, true)).collect()),
        );
        let moves = NativeMoves::of_sources(vec![broken.clone(), works.clone()], None);
        for byte in 0..40 {
            moves.known.write().unwrap().clear();
            assert!(moves.of(&TxHash::with_last_byte(byte), 1).await.is_some());
        }
        assert_eq!(broken.asked.load(Ordering::SeqCst), 5);
        assert_eq!(works.asked.load(Ordering::SeqCst), 40);
    }
}

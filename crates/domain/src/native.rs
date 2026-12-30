use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    fmt,
};

use alloy_primitives::{B256, U256};

use crate::chain::{Bucket, ChainAsset, TxRef};

pub const LONGEST_RAW: usize = 4_096;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum OriginPart {
    Transaction,
    Receipt,
    Log,
    InnerCall,
}

impl OriginPart {
    pub fn as_str(self) -> &'static str {
        match self {
            OriginPart::Transaction => "transaction",
            OriginPart::Receipt => "receipt",
            OriginPart::Log => "log",
            OriginPart::InnerCall => "inner_call",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Origin {
    pub part: OriginPart,
    pub index: Option<u32>,
    pub path: String,
}

impl Origin {
    pub fn transaction(path: impl Into<String>) -> Self {
        Self {
            part: OriginPart::Transaction,
            index: None,
            path: path.into(),
        }
    }

    pub fn receipt(path: impl Into<String>) -> Self {
        Self {
            part: OriginPart::Receipt,
            index: None,
            path: path.into(),
        }
    }

    pub fn log(index: u32, path: impl Into<String>) -> Self {
        Self {
            part: OriginPart::Log,
            index: Some(index),
            path: path.into(),
        }
    }

    pub fn inner_call(index: u32, path: impl Into<String>) -> Self {
        Self {
            part: OriginPart::InnerCall,
            index: Some(index),
            path: path.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Applied,
    Undone,
    Unknown,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Applied => "applied",
            Outcome::Undone => "undone",
            Outcome::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeKind {
    Transfer,
    Call,
    Creation,
    Approval,
    Operation,
}

impl NativeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            NativeKind::Transfer => "transfer",
            NativeKind::Call => "call",
            NativeKind::Creation => "creation",
            NativeKind::Approval => "approval",
            NativeKind::Operation => "operation",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeAmount {
    pub asset: ChainAsset,
    pub item: Option<U256>,
    pub amount: U256,
    pub exact: bool,
}

impl NativeAmount {
    pub fn of(asset: ChainAsset, amount: U256) -> Self {
        Self {
            asset,
            item: None,
            amount,
            exact: true,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RawText {
    pub text: String,
    pub cut: bool,
}

impl RawText {
    pub fn new(mut text: String) -> Self {
        let cut = text.len() > LONGEST_RAW;
        if cut {
            let end = (0..=LONGEST_RAW)
                .rev()
                .find(|end| text.is_char_boundary(*end))
                .unwrap_or_default();
            text.truncate(end);
        }
        Self { text, cut }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct EvmTx {
    pub tx_type: Option<u64>,
    pub nonce: Option<u64>,
    pub gas_limit: Option<u64>,
    pub gas_used: Option<u64>,
    pub gas_price: Option<U256>,
    pub selector: Option<[u8; 4]>,
    pub input_bytes: u64,
    pub revert_reason: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EvmDetail {
    Transaction(EvmTx),
    Log {
        log_index: Option<u64>,
        topic: Option<B256>,
    },
    InnerCall {
        call: String,
        depth: u32,
        selector: Option<[u8; 4]>,
        gas_used: Option<u64>,
        error: Option<String>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Memo {
    pub hex: String,
    pub text: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TronTx {
    pub result: Option<String>,
    pub revert_reason: Option<String>,
    pub note: Option<Memo>,
    pub fee: Option<u64>,
    pub fee_limit: Option<u64>,
    pub energy_used: Option<u64>,
    pub bandwidth_used: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TronDetail {
    Transaction(TronTx),
    Contract {
        contract: String,
        selector: Option<[u8; 4]>,
        resource: Option<String>,
        parameters: RawText,
    },
    Log {
        topic: Option<B256>,
    },
    InnerCall {
        hash: Option<String>,
        note: Option<Memo>,
        rejected: bool,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NativeDetail {
    Evm(EvmDetail),
    Tron(TronDetail),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeLink {
    pub order: u32,
    pub origin: Origin,
    pub kind: NativeKind,
    pub from: Option<Bucket>,
    pub to: Option<Bucket>,
    pub amount: Option<NativeAmount>,
    pub outcome: Outcome,
    pub detail: NativeDetail,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Puzzle {
    UnknownEvent,
    UnknownOperation,
    UnknownCall,
    Malformed(&'static str),
}

impl Puzzle {
    pub fn code(self) -> &'static str {
        match self {
            Puzzle::UnknownEvent => "unknown_event",
            Puzzle::UnknownOperation => "unknown_operation",
            Puzzle::UnknownCall => "unknown_call",
            Puzzle::Malformed(_) => "malformed",
        }
    }

    pub fn field(self) -> Option<&'static str> {
        match self {
            Puzzle::Malformed(field) => Some(field),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Unrecognized {
    pub order: u32,
    pub origin: Origin,
    pub puzzle: Puzzle,
    pub at: Option<Bucket>,
    pub raw: RawText,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InnerCalls {
    Stored,
    NotStored,
    NoCode,
}

impl InnerCalls {
    pub fn as_str(self) -> &'static str {
        match self {
            InnerCalls::Stored => "stored",
            InnerCalls::NotStored => "not_stored",
            InnerCalls::NoCode => "no_code",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativePlace {
    pub block: u64,
    pub index: u32,
    pub timestamp: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeTransaction {
    pub tx: TxRef,
    pub place: NativePlace,
    pub outcome: Outcome,
    pub operation: Option<String>,
    pub receipt_stored: bool,
    pub inner_calls: InnerCalls,
    pub detail: NativeDetail,
    links: Vec<NativeLink>,
    unrecognized: Vec<Unrecognized>,
}

impl NativeTransaction {
    pub fn new(tx: TxRef, place: NativePlace, detail: NativeDetail) -> Self {
        Self {
            tx,
            place,
            outcome: Outcome::Unknown,
            operation: None,
            receipt_stored: false,
            inner_calls: InnerCalls::NotStored,
            detail,
            links: Vec::new(),
            unrecognized: Vec::new(),
        }
    }

    pub fn links(&self) -> &[NativeLink] {
        &self.links
    }

    pub fn unrecognized(&self) -> &[Unrecognized] {
        &self.unrecognized
    }

    pub fn entries(&self) -> usize {
        self.links.len() + self.unrecognized.len()
    }

    fn next(&self) -> u32 {
        u32::try_from(self.entries()).unwrap_or(u32::MAX)
    }

    pub fn link(
        &mut self,
        origin: Origin,
        kind: NativeKind,
        (from, to): (Option<Bucket>, Option<Bucket>),
        amount: Option<NativeAmount>,
        outcome: Outcome,
        detail: NativeDetail,
    ) {
        self.links.push(NativeLink {
            order: self.next(),
            origin,
            kind,
            from,
            to,
            amount,
            outcome,
            detail,
        });
    }

    pub fn puzzle(&mut self, origin: Origin, puzzle: Puzzle, at: Option<Bucket>, raw: String) {
        self.unrecognized.push(Unrecognized {
            order: self.next(),
            origin,
            puzzle,
            at,
            raw: RawText::new(raw),
        });
    }

    fn buckets(&self) -> impl Iterator<Item = &Bucket> {
        self.links
            .iter()
            .flat_map(|link| [link.from.as_ref(), link.to.as_ref()])
            .chain(self.unrecognized.iter().map(|puzzle| puzzle.at.as_ref()))
            .flatten()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct NativeLimits {
    pub max_transactions: usize,
    pub max_nodes: usize,
    pub max_entries: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeLimit {
    Transactions,
    Nodes,
    Entries,
}

impl NativeLimit {
    pub fn as_str(self) -> &'static str {
        match self {
            NativeLimit::Transactions => "transactions",
            NativeLimit::Nodes => "nodes",
            NativeLimit::Entries => "entries",
        }
    }
}

impl fmt::Display for NativeLimit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the graph is full: {}", self.as_str())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeNode {
    pub bucket: Bucket,
    pub transactions: u32,
}

#[derive(Debug, Default)]
pub struct NativeGraph {
    nodes: Vec<NativeNode>,
    known: HashMap<Bucket, usize>,
    taken: HashSet<TxRef>,
    transactions: Vec<NativeTransaction>,
    entries: usize,
    truncated: Option<NativeLimit>,
}

impl NativeGraph {
    pub fn nodes(&self) -> &[NativeNode] {
        &self.nodes
    }

    pub fn transactions(&self) -> &[NativeTransaction] {
        &self.transactions
    }

    pub fn truncated(&self) -> Option<NativeLimit> {
        self.truncated
    }

    pub fn truncate(&mut self, limit: NativeLimit) {
        self.truncated.get_or_insert(limit);
    }

    pub fn admit(
        &mut self,
        transaction: NativeTransaction,
        limits: &NativeLimits,
    ) -> Result<(), NativeLimit> {
        if self.taken.contains(&transaction.tx) {
            return Ok(());
        }
        let touched: HashSet<&Bucket> = transaction.buckets().collect();
        let fresh = touched
            .iter()
            .filter(|bucket| !self.known.contains_key(**bucket))
            .count();
        let limit = if self.transactions.len() >= limits.max_transactions {
            Some(NativeLimit::Transactions)
        } else if self.nodes.len() + fresh > limits.max_nodes {
            Some(NativeLimit::Nodes)
        } else if self.entries + transaction.entries() > limits.max_entries {
            Some(NativeLimit::Entries)
        } else {
            None
        };
        if let Some(limit) = limit {
            self.truncate(limit);
            return Err(limit);
        }

        let mut counted = HashSet::new();
        for bucket in transaction.buckets() {
            if !counted.insert(bucket) {
                continue;
            }
            match self.known.entry(bucket.clone()) {
                Entry::Occupied(slot) => {
                    if let Some(node) = self.nodes.get_mut(*slot.get()) {
                        node.transactions += 1;
                    }
                }
                Entry::Vacant(slot) => {
                    slot.insert(self.nodes.len());
                    self.nodes.push(NativeNode {
                        bucket: bucket.clone(),
                        transactions: 1,
                    });
                }
            }
        }
        self.entries += transaction.entries();
        self.taken.insert(transaction.tx.clone());
        self.transactions.push(transaction);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::{AssetKind, ChainAddress, ETHEREUM};

    fn account(byte: u8) -> Option<Bucket> {
        ChainAddress::new(ETHEREUM, &[byte; 20]).map(Bucket::Account)
    }

    fn transaction(id: u8, to: Option<Bucket>) -> NativeTransaction {
        let detail = NativeDetail::Evm(EvmDetail::Transaction(EvmTx::default()));
        let mut transaction = NativeTransaction::new(
            TxRef {
                chain: ETHEREUM,
                id: Box::new([id]),
            },
            NativePlace {
                block: 1,
                index: 0,
                timestamp: None,
            },
            detail.clone(),
        );
        transaction.link(
            Origin::transaction("tx.value"),
            NativeKind::Transfer,
            (account(1), to),
            Some(NativeAmount::of(
                ChainAsset {
                    chain: ETHEREUM,
                    kind: AssetKind::Native,
                },
                U256::from(5u64),
            )),
            Outcome::Applied,
            detail,
        );
        transaction
    }

    fn limits(max_transactions: usize, max_nodes: usize, max_entries: usize) -> NativeLimits {
        NativeLimits {
            max_transactions,
            max_nodes,
            max_entries,
        }
    }

    #[test]
    fn a_link_without_a_recipient_still_makes_a_node() {
        let mut graph = NativeGraph::default();
        graph.admit(transaction(1, None), &limits(5, 5, 5)).unwrap();
        assert_eq!(graph.nodes().len(), 1);
        assert_eq!(graph.transactions()[0].links().len(), 1);
    }

    #[test]
    fn a_transaction_is_taken_whole_or_not_at_all() {
        let mut graph = NativeGraph::default();
        let tight = limits(5, 2, 5);
        graph.admit(transaction(1, account(2)), &tight).unwrap();
        assert_eq!(
            graph.admit(transaction(2, account(3)), &tight),
            Err(NativeLimit::Nodes)
        );
        assert_eq!(graph.nodes().len(), 2);
        assert_eq!(graph.transactions().len(), 1);
        assert_eq!(graph.truncated(), Some(NativeLimit::Nodes));
    }

    #[test]
    fn every_limit_names_itself_and_a_repeat_is_not_counted() {
        let mut graph = NativeGraph::default();
        let one = limits(1, 9, 9);
        graph.admit(transaction(1, account(2)), &one).unwrap();
        graph.admit(transaction(1, account(2)), &one).unwrap();
        assert_eq!(graph.nodes()[0].transactions, 1);
        assert_eq!(graph.truncated(), None);
        assert_eq!(
            graph.admit(transaction(2, account(2)), &one),
            Err(NativeLimit::Transactions)
        );
        let mut graph = NativeGraph::default();
        assert_eq!(
            graph.admit(transaction(1, account(2)), &limits(9, 9, 0)),
            Err(NativeLimit::Entries)
        );
    }

    #[test]
    fn long_raw_data_is_cut_on_a_letter_and_says_so() {
        let cut = RawText::new("ы".repeat(LONGEST_RAW));
        assert!(cut.cut);
        assert_eq!(cut.text.len(), LONGEST_RAW);
        assert!(!RawText::new("{}".to_owned()).cut);
        assert!(RawText::new(format!("a{}", "ы".repeat(LONGEST_RAW))).cut);
    }
}

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use alloy_primitives::{B256, TxHash, U256, U512, b256};

use domain::eth::{
    ContractAction, EthAddress, EthLog, Interaction, InteractionKind, MinedTx, TagSource, TxMeta,
    graph::NativeTransfer,
};

pub(crate) const TRANSFER_TOPIC: B256 =
    b256!("0xddf252ad1be2c89b69c2b068fc378daa952ba7f163c4a11628f55a4df523b3ef");
pub(crate) const DEPOSIT_TOPIC: B256 =
    b256!("0xe1fffcc4923d04b559f4d29a8bfc6cda04eb5b0d3c460751c2402c5c5cc9109c");
pub(crate) const WITHDRAWAL_TOPIC: B256 =
    b256!("0x7fcf532c15f0a6db0bd6d0e038bea71d30d808c7d98cb3bf7268a95bf5081b65");

pub const SYNTHETIC_SLOT: u32 = 1 << 31;
pub const FULL_SHARE_BPS: u64 = 10_000;
const SETTLE_PASSES: usize = 6;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum Asset {
    Native,
    Token(EthAddress),
    Issued(String),
}

impl Asset {
    fn of_token(token: &EthAddress) -> Self {
        if *token == EthAddress::ZERO {
            Asset::Native
        } else {
            Asset::Token(*token)
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MoveKind {
    Value,
    Transfer,
    Issued,
    Wrap,
    Unwrap,
    Payout,
}

impl MoveKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MoveKind::Value => "value",
            MoveKind::Transfer => "transfer",
            MoveKind::Issued => "issued",
            MoveKind::Wrap => "wrap",
            MoveKind::Unwrap => "unwrap",
            MoveKind::Payout => "payout",
        }
    }

    pub fn shown(self) -> bool {
        !matches!(self, MoveKind::Wrap | MoveKind::Unwrap)
    }
}

#[derive(Clone, Debug)]
pub struct Move {
    slot: u32,
    kind: MoveKind,
    asset: Asset,
    from: EthAddress,
    to: EthAddress,
    amount: U256,
}

#[derive(Clone, Debug)]
pub struct Conversion {
    slot: u32,
    pool: EthAddress,
    asset_in: Asset,
    asset_out: Asset,
    amount_out: U256,
}

#[derive(Clone, Debug)]
pub struct TxFlow {
    meta: TxMeta,
    sender: EthAddress,
    moves: Vec<Move>,
    conversions: Vec<Conversion>,
}

impl TxFlow {
    pub fn read(
        mined: &MinedTx,
        interactions: &[Interaction],
        wrapped_native: Option<&EthAddress>,
    ) -> Option<Self> {
        let tx = mined.tx();
        let receipt = mined.receipt();
        if !receipt.succeeded() || tx.action().is_some() {
            return None;
        }

        let sender = *tx.from();
        let mut flow = TxFlow {
            meta: TxMeta::from(tx),
            sender,
            moves: Vec::new(),
            conversions: Vec::new(),
        };

        if let Some(asset) = tx.asset() {
            let to = *tx.to()?;
            flow.moves.push(Move {
                slot: 0,
                kind: MoveKind::Issued,
                asset: Asset::Issued(asset.id().to_owned()),
                from: sender,
                to,
                amount: tx.amount(),
            });
            return Some(flow);
        }

        let mut synthetic = SYNTHETIC_SLOT;
        let mut next_synthetic = || {
            let slot = synthetic;
            synthetic = synthetic.saturating_add(1);
            slot
        };

        let receiver = tx.to().or(receipt.contract_address()).copied();
        if let Some(to) = receiver
            && !tx.amount().is_zero()
        {
            let plain = tx.to().is_some() && tx.data().is_empty() && to != EthAddress::ZERO;
            let sent = (0u32..).zip(interactions).find_map(|(slot, interaction)| {
                matches!(
                    interaction.kind(),
                    InteractionKind::NativeTransfer(native) if !native.is_inner()
                )
                .then_some(slot)
            });
            flow.moves.push(Move {
                slot: sent
                    .or(plain.then_some(0))
                    .unwrap_or_else(&mut next_synthetic),
                kind: MoveKind::Value,
                asset: Asset::Native,
                from: sender,
                to,
                amount: tx.amount(),
            });
        }

        let inner: Vec<(u32, &NativeTransfer)> = (0u32..)
            .zip(interactions)
            .filter_map(|(slot, interaction)| match interaction.kind() {
                InteractionKind::NativeTransfer(native) if native.is_inner() => {
                    Some((slot, native))
                }
                _ => None,
            })
            .collect();

        let mut transfers = 0u32;
        for log in receipt.logs() {
            if let Some((from, to, amount)) = transfer_of(log) {
                flow.moves.push(Move {
                    slot: transfers,
                    kind: MoveKind::Transfer,
                    asset: Asset::Token(*log.address()),
                    from,
                    to,
                    amount,
                });
                transfers += 1;
                continue;
            }

            let Some(weth) = wrapped_native.filter(|weth| *weth == log.address()) else {
                continue;
            };
            if let Some((holder, amount)) = wrapping_of(log, DEPOSIT_TOPIC) {
                if tx.to() != Some(weth) {
                    flow.moves.push(Move {
                        slot: next_synthetic(),
                        kind: MoveKind::Wrap,
                        asset: Asset::Native,
                        from: holder,
                        to: *weth,
                        amount,
                    });
                }
                flow.moves.push(Move {
                    slot: next_synthetic(),
                    kind: MoveKind::Wrap,
                    asset: Asset::Token(*weth),
                    from: *weth,
                    to: holder,
                    amount,
                });
                flow.conversions.push(Conversion {
                    slot: SYNTHETIC_SLOT,
                    pool: *weth,
                    asset_in: Asset::Native,
                    asset_out: Asset::Token(*weth),
                    amount_out: amount,
                });
            } else if let Some((holder, amount)) = wrapping_of(log, WITHDRAWAL_TOPIC) {
                flow.moves.push(Move {
                    slot: next_synthetic(),
                    kind: MoveKind::Unwrap,
                    asset: Asset::Token(*weth),
                    from: holder,
                    to: *weth,
                    amount,
                });
                flow.moves.push(Move {
                    slot: next_synthetic(),
                    kind: MoveKind::Unwrap,
                    asset: Asset::Native,
                    from: *weth,
                    to: holder,
                    amount,
                });
                flow.conversions.push(Conversion {
                    slot: SYNTHETIC_SLOT,
                    pool: *weth,
                    asset_in: Asset::Token(*weth),
                    asset_out: Asset::Native,
                    amount_out: amount,
                });
                if inner.is_empty() && holder != sender && tx.to() == Some(&holder) {
                    flow.moves.push(Move {
                        slot: next_synthetic(),
                        kind: MoveKind::Payout,
                        asset: Asset::Native,
                        from: holder,
                        to: sender,
                        amount,
                    });
                }
            }
        }

        for (slot, native) in inner {
            let wraps =
                wrapped_native.is_some_and(|weth| weth == native.from() || weth == native.to());
            if wraps {
                continue;
            }
            flow.moves.push(Move {
                slot,
                kind: MoveKind::Value,
                asset: Asset::Native,
                from: *native.from(),
                to: *native.to(),
                amount: native.amount(),
            });
        }

        for (slot, interaction) in (0u32..).zip(interactions) {
            if let InteractionKind::ContractInteraction {
                contract_interaction_type: ContractAction::Swap(swap),
                ..
            } = interaction.kind()
            {
                flow.conversions.push(Conversion {
                    slot,
                    pool: *swap.pool().address(),
                    asset_in: Asset::of_token(swap.token_in()),
                    asset_out: Asset::of_token(swap.token_out()),
                    amount_out: swap.amount_out(),
                });
            }
        }

        Some(flow)
    }

    pub fn meta(&self) -> &TxMeta {
        &self.meta
    }

    pub fn pools(&self) -> impl Iterator<Item = &EthAddress> {
        self.conversions.iter().map(|conversion| &conversion.pool)
    }
}

pub(crate) fn transfer_of(log: &EthLog) -> Option<(EthAddress, EthAddress, U256)> {
    let topics = log.topics();
    if topics.first() != Some(&TRANSFER_TOPIC) || topics.len() != 3 || log.data().len() != 32 {
        return None;
    }
    Some((
        EthAddress::from_word(topics[1]),
        EthAddress::from_word(topics[2]),
        U256::from_be_slice(log.data()),
    ))
}

pub(crate) fn wrapping_of(log: &EthLog, topic: B256) -> Option<(EthAddress, U256)> {
    let topics = log.topics();
    if topics.first() != Some(&topic) || topics.len() != 2 || log.data().len() != 32 {
        return None;
    }
    Some((
        EthAddress::from_word(topics[1]),
        U256::from_be_slice(log.data()),
    ))
}

pub fn wrapped_native(chain_id: u64) -> Option<EthAddress> {
    let raw = match chain_id {
        1 => "0xc02aaa39b223fe8d0a0e5c4f27ead9083c756cc2",
        10 | 8453 => "0x4200000000000000000000000000000000000006",
        728126428 => "0x891cdb91d149f23b1a45d9c5ca78a88d0cb44c18",
        _ => return None,
    };
    raw.parse().ok()
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TaintMethod {
    #[default]
    Haircut,
    Fifo,
    Poison,
}

impl TaintMethod {
    pub const ALL: [TaintMethod; 3] =
        [TaintMethod::Haircut, TaintMethod::Fifo, TaintMethod::Poison];

    pub fn as_str(self) -> &'static str {
        match self {
            TaintMethod::Haircut => "haircut",
            TaintMethod::Fifo => "fifo",
            TaintMethod::Poison => "poison",
        }
    }

    fn carry(self, amount: U256, part: U256, whole: U256) -> U256 {
        match self {
            TaintMethod::Poison if !part.is_zero() && !whole.is_zero() => amount,
            _ => share(amount, part, whole),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TaintPolicy {
    pub min_share_bps: u64,
    pub method: TaintMethod,
}

impl Default for TaintPolicy {
    fn default() -> Self {
        Self {
            min_share_bps: 100,
            method: TaintMethod::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Direction {
    #[default]
    Forward,
    Backward,
}

impl Direction {
    pub fn as_str(self) -> &'static str {
        match self {
            Direction::Forward => "forward",
            Direction::Backward => "backward",
        }
    }
}

#[derive(Debug, Default)]
pub struct TaintScope {
    pub seeds: HashSet<EthAddress>,
    pub tracked: HashSet<EthAddress>,
    pub sinks: HashSet<EthAddress>,
    pub owners: HashSet<EthAddress>,
    pub openings: Openings,
    pub loose: bool,
}

impl TaintScope {
    fn holds(&self, address: &EthAddress) -> bool {
        (self.tracked.contains(address) || self.seeds.contains(address))
            && !self.sinks.contains(address)
    }

    fn unseen_tainted(&self, from: &EthAddress, sender: &EthAddress) -> bool {
        self.seeds.contains(from) && (self.loose || from == sender)
    }

    fn receipt_tainted(&self, to: &EthAddress) -> bool {
        self.seeds.contains(to) && !self.owners.contains(to)
    }

    fn opening(&self, key: &Key, method: TaintMethod) -> Holding {
        let mut holding = Holding::default();
        if let Some(amount) = self.openings.get(key).filter(|amount| !amount.is_zero()) {
            let tainted = if self.seeds.contains(&key.0) {
                *amount
            } else {
                U256::ZERO
            };
            holding.credit(*amount, tainted, method);
        }
        holding
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Lot {
    amount: U256,
    tainted: U256,
}

impl Lot {
    fn joins(&self, next: &Lot) -> bool {
        (self.tainted.is_zero() && next.tainted.is_zero())
            || (self.tainted == self.amount && next.tainted == next.amount)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Holding {
    total: U256,
    tainted: U256,
    lots: VecDeque<Lot>,
}

impl Holding {
    pub fn total(&self) -> U256 {
        self.total
    }

    pub fn tainted(&self) -> U256 {
        self.tainted
    }

    fn credit(&mut self, amount: U256, tainted: U256, method: TaintMethod) {
        let tainted = tainted.min(amount);
        self.total = self.total.saturating_add(amount);
        self.tainted = self.tainted.saturating_add(tainted);
        match method {
            TaintMethod::Haircut => {}
            TaintMethod::Poison => {
                if !self.tainted.is_zero() {
                    self.tainted = self.total;
                }
            }
            TaintMethod::Fifo => {
                let lot = Lot { amount, tainted };
                if amount.is_zero() {
                    return;
                }
                match self.lots.back_mut() {
                    Some(last) if last.joins(&lot) => {
                        last.amount = last.amount.saturating_add(amount);
                        last.tainted = last.tainted.saturating_add(tainted);
                    }
                    _ => self.lots.push_back(lot),
                }
            }
        }
    }

    fn debit(&mut self, amount: U256, unseen_tainted: bool, method: TaintMethod) -> U256 {
        if amount > self.total {
            let unseen = amount - self.total;
            let dirty = if unseen_tainted { unseen } else { U256::ZERO };
            self.total = amount;
            self.tainted = self.tainted.saturating_add(dirty);
            if method == TaintMethod::Fifo {
                self.lots.push_front(Lot {
                    amount: unseen,
                    tainted: dirty,
                });
            }
        }
        let tainted = match method {
            TaintMethod::Fifo => self.oldest(amount),
            _ => method.carry(amount, self.tainted, self.total),
        };
        self.total = self.total.saturating_sub(amount);
        self.tainted = match method {
            TaintMethod::Poison if !self.tainted.is_zero() => self.total,
            _ => self.tainted.saturating_sub(tainted),
        };
        tainted
    }

    fn oldest(&mut self, amount: U256) -> U256 {
        let mut left = amount;
        let mut tainted = U256::ZERO;
        while !left.is_zero() {
            let Some(lot) = self.lots.front_mut() else {
                break;
            };
            let taken = left.min(lot.amount);
            let dirty = share(taken, lot.tainted, lot.amount);
            lot.amount = lot.amount.saturating_sub(taken);
            lot.tainted = lot.tainted.saturating_sub(dirty);
            tainted = tainted.saturating_add(dirty);
            left = left.saturating_sub(taken);
            if lot.amount.is_zero() {
                self.lots.pop_front();
            }
        }
        tainted
    }
}

pub fn share(amount: U256, part: U256, whole: U256) -> U256 {
    if whole.is_zero() || part.is_zero() {
        return U256::ZERO;
    }
    if part >= whole {
        return amount;
    }
    let product: U512 = amount.widening_mul(part);
    let quotient = product / U512::from(whole);
    let limbs = quotient.as_limbs();
    if limbs[4..].iter().any(|limb| *limb != 0) {
        return amount;
    }
    U256::from_limbs([limbs[0], limbs[1], limbs[2], limbs[3]])
}

#[derive(Clone, Debug)]
pub struct TaintedMove {
    meta: TxMeta,
    slot: u32,
    kind: MoveKind,
    asset: Asset,
    from: EthAddress,
    to: EthAddress,
    amount: U256,
    tainted: U256,
}

impl TaintedMove {
    pub fn meta(&self) -> &TxMeta {
        &self.meta
    }

    pub fn tx_hash(&self) -> &TxHash {
        self.meta.tx_hash()
    }

    pub fn slot(&self) -> u32 {
        self.slot
    }

    pub fn kind(&self) -> MoveKind {
        self.kind
    }

    pub fn asset(&self) -> &Asset {
        &self.asset
    }

    pub fn from(&self) -> &EthAddress {
        &self.from
    }

    pub fn to(&self) -> &EthAddress {
        &self.to
    }

    pub fn amount(&self) -> U256 {
        self.amount
    }

    pub fn tainted(&self) -> U256 {
        self.tainted
    }

    pub fn share_bps(&self) -> u64 {
        let bps = share(U256::from(FULL_SHARE_BPS), self.tainted, self.amount);
        bps.try_into().unwrap_or(FULL_SHARE_BPS)
    }

    pub fn source(&self) -> Option<TagSource> {
        match self.kind {
            MoveKind::Payout => Some(TagSource::heuristic("eth_payout_from_logs", 1)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SwapThrough {
    pub meta: TxMeta,
    pub slot: u32,
    pub pool: EthAddress,
}

#[derive(Debug, Default)]
pub struct TaintTrace {
    moves: Vec<TaintedMove>,
    swaps: Vec<SwapThrough>,
    held: Vec<(EthAddress, Asset, Holding)>,
    transit: HashSet<EthAddress>,
    stranded: Vec<EthAddress>,
    landed: Vec<Landing>,
}

#[derive(Clone, Debug)]
pub struct Landing {
    pub address: EthAddress,
    pub asset: Asset,
    pub tainted: U256,
    pub first: u64,
    pub last: u64,
}

impl TaintTrace {
    pub fn moves(&self) -> &[TaintedMove] {
        &self.moves
    }

    pub fn swaps(&self) -> &[SwapThrough] {
        &self.swaps
    }

    pub fn held(&self) -> &[(EthAddress, Asset, Holding)] {
        &self.held
    }

    pub fn landed(&self) -> &[Landing] {
        &self.landed
    }

    pub fn transit(&self) -> &HashSet<EthAddress> {
        &self.transit
    }

    pub fn reached<'a>(&'a self, scope: &'a TaintScope) -> impl Iterator<Item = EthAddress> + 'a {
        self.stranded.iter().copied().filter(move |to| {
            !scope.tracked.contains(to)
                && !scope.seeds.contains(to)
                && !scope.sinks.contains(to)
                && !self.transit.contains(to)
                && *to != EthAddress::ZERO
        })
    }
}

type Key = (EthAddress, Asset);

pub type Openings = HashMap<(EthAddress, Asset), U256>;

pub fn spending(flows: &[TxFlow], tracked: &HashSet<EthAddress>) -> HashMap<Key, usize> {
    let mut found: HashMap<Key, usize> = HashMap::new();
    for moved in flows.iter().flat_map(|flow| &flow.moves) {
        if tracked.contains(&moved.from) {
            *found.entry((moved.from, moved.asset.clone())).or_default() += 1;
        }
    }
    found
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Inflow {
    total: U256,
    tainted: U256,
}

pub fn order(flows: &mut Vec<TxFlow>) {
    let transit: HashSet<EthAddress> = flows.iter().flat_map(TxFlow::pools).copied().collect();
    flows.sort_by(|left, right| {
        left.meta
            .block_number()
            .cmp(&right.meta.block_number())
            .then_with(|| left.meta.tx_hash().cmp(right.meta.tx_hash()))
    });

    let mut ordered = Vec::with_capacity(flows.len());
    let mut rest = std::mem::take(flows).into_iter().peekable();
    while let Some(first) = rest.next() {
        let block = first.meta.block_number();
        let mut same = vec![first];
        while let Some(next) = rest.next_if(|flow| flow.meta.block_number() == block) {
            same.push(next);
        }
        ordered.extend(order_block(same, &transit));
    }
    *flows = ordered;
}

fn order_block(flows: Vec<TxFlow>, transit: &HashSet<EthAddress>) -> Vec<TxFlow> {
    if flows.len() < 2 {
        return flows;
    }

    let holders = |pick: fn(&Move) -> EthAddress| -> Vec<HashSet<EthAddress>> {
        flows
            .iter()
            .map(|flow| {
                flow.moves
                    .iter()
                    .map(pick)
                    .filter(|address| !transit.contains(address))
                    .collect()
            })
            .collect()
    };
    let credits = holders(|moved| moved.to);
    let debits = holders(|moved| moved.from);

    let mut waits: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); flows.len()];
    for (later, debited) in debits.iter().enumerate() {
        for (earlier, credited) in credits.iter().enumerate() {
            if earlier != later && !debited.is_disjoint(credited) {
                waits[later].insert(earlier);
            }
        }
    }

    let mut done = vec![false; flows.len()];
    let mut picked = Vec::with_capacity(flows.len());
    while picked.len() < flows.len() {
        let next = (0..flows.len())
            .find(|index| !done[*index] && waits[*index].iter().all(|wait| done[*wait]))
            .or_else(|| (0..flows.len()).find(|index| !done[*index]));
        let Some(next) = next else {
            break;
        };
        done[next] = true;
        picked.push(next);
    }

    let mut slots: Vec<Option<TxFlow>> = flows.into_iter().map(Some).collect();
    picked
        .into_iter()
        .filter_map(|index| slots[index].take())
        .collect()
}

pub fn trace(flows: &[TxFlow], scope: &TaintScope, policy: TaintPolicy) -> TaintTrace {
    let transit: HashSet<EthAddress> = flows.iter().flat_map(TxFlow::pools).copied().collect();
    let mut held: HashMap<Key, Holding> = HashMap::new();
    let mut moves = Vec::new();
    let mut swaps = Vec::new();
    let mut stranded: HashSet<EthAddress> = HashSet::new();
    let mut landed: HashMap<Key, Landing> = HashMap::new();

    for flow in flows {
        let settled = settle(flow, scope, &transit, &held, policy.method);
        for (key, holding) in settled.held {
            held.insert(key, holding);
        }
        for (key, left) in &settled.left {
            if !left.tainted.is_zero() {
                let at = flow.meta.timestamp();
                let landing = landed.entry(key.clone()).or_insert_with(|| Landing {
                    address: key.0,
                    asset: key.1.clone(),
                    tainted: U256::ZERO,
                    first: at,
                    last: at,
                });
                landing.tainted = landing.tainted.saturating_add(left.tainted);
                landing.first = landing.first.min(at);
                landing.last = landing.last.max(at);
            }
            let received = settled.received.get(key).copied().unwrap_or_default();
            if significant(received, left.tainted, policy) {
                stranded.insert(key.0);
            }
        }

        for (moved, tainted) in flow.moves.iter().zip(settled.tainted) {
            if !significant(moved.amount, tainted, policy) {
                continue;
            }
            moves.push(TaintedMove {
                meta: flow.meta.clone(),
                slot: moved.slot,
                kind: moved.kind,
                asset: moved.asset.clone(),
                from: moved.from,
                to: moved.to,
                amount: moved.amount,
                tainted,
            });
        }

        for conversion in &flow.conversions {
            let fed = settled
                .inflow
                .get(&(conversion.pool, conversion.asset_in.clone()))
                .is_some_and(|inflow| significant(inflow.total, inflow.tainted, policy));
            if fed && conversion.slot < SYNTHETIC_SLOT {
                swaps.push(SwapThrough {
                    meta: flow.meta.clone(),
                    slot: conversion.slot,
                    pool: conversion.pool,
                });
            }
        }
    }

    let mut held: Vec<(EthAddress, Asset, Holding)> = held
        .into_iter()
        .filter(|(_, holding)| !holding.tainted.is_zero())
        .map(|((address, asset), holding)| (address, asset, holding))
        .collect();
    held.sort_by_key(|(address, _, _)| address.hex());
    let mut stranded: Vec<EthAddress> = stranded.into_iter().collect();
    stranded.sort_by_key(EthAddress::hex);
    let mut landed: Vec<Landing> = landed.into_values().collect();
    landed.sort_by_key(|landing| (landing.address.hex(), asset_order(&landing.asset)));

    TaintTrace {
        landed,
        moves,
        swaps,
        held,
        transit,
        stranded,
    }
}

const DEADLINE_PASSES: usize = 16;

#[derive(Clone, Debug)]
pub struct Origin {
    address: EthAddress,
    asset: Asset,
    amount: U256,
    upstream: bool,
}

impl Origin {
    pub fn address(&self) -> &EthAddress {
        &self.address
    }

    pub fn asset(&self) -> &Asset {
        &self.asset
    }

    pub fn amount(&self) -> U256 {
        self.amount
    }

    pub fn upstream(&self) -> bool {
        self.upstream
    }
}

#[derive(Debug, Default)]
pub struct Backtrace {
    trace: TaintTrace,
    origins: Vec<Origin>,
    received: Vec<(Asset, U256)>,
    considered: usize,
}

impl Backtrace {
    pub fn trace(&self) -> &TaintTrace {
        &self.trace
    }

    pub fn origins(&self) -> &[Origin] {
        &self.origins
    }

    pub fn received(&self) -> &[(Asset, U256)] {
        &self.received
    }

    pub fn considered(&self) -> usize {
        self.considered
    }
}

fn deadlines(
    flows: &[TxFlow],
    targets: &HashSet<EthAddress>,
    tracked: &HashSet<EthAddress>,
) -> HashMap<EthAddress, u64> {
    let mut deadlines: HashMap<EthAddress, u64> =
        targets.iter().map(|address| (*address, u64::MAX)).collect();
    for _ in 0..DEADLINE_PASSES {
        let mut changed = false;
        for flow in flows {
            let block = flow.meta.block_number();
            for moved in &flow.moves {
                if !tracked.contains(&moved.from) || targets.contains(&moved.from) {
                    continue;
                }
                let Some(limit) = deadlines.get(&moved.to).copied() else {
                    continue;
                };
                if block > limit {
                    continue;
                }
                match deadlines.get(&moved.from) {
                    Some(known) if *known >= block => {}
                    _ => {
                        deadlines.insert(moved.from, block);
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    deadlines
}

fn feeders(
    flows: &[TxFlow],
    targets: &HashSet<EthAddress>,
    tracked: &HashSet<EthAddress>,
) -> HashMap<EthAddress, usize> {
    let transit: HashSet<EthAddress> = flows.iter().flat_map(TxFlow::pools).copied().collect();
    let deadlines = deadlines(flows, targets, tracked);
    let mut fed: HashMap<EthAddress, usize> = HashMap::new();
    for flow in flows {
        let block = flow.meta.block_number();
        for moved in &flow.moves {
            let Some(deadline) = deadlines.get(&moved.to) else {
                continue;
            };
            if block > *deadline
                || targets.contains(&moved.from)
                || transit.contains(&moved.from)
                || moved.from == EthAddress::ZERO
                || moved.amount.is_zero()
            {
                continue;
            }
            *fed.entry(moved.from).or_default() += 1;
        }
    }
    fed
}

pub fn upstream(
    flows: &[TxFlow],
    targets: &HashSet<EthAddress>,
    tracked: &HashSet<EthAddress>,
) -> Vec<EthAddress> {
    let mut found: Vec<EthAddress> = feeders(flows, targets, tracked)
        .into_keys()
        .filter(|address| !tracked.contains(address))
        .collect();
    found.sort_by_key(EthAddress::hex);
    found
}

pub(crate) fn asset_order(asset: &Asset) -> String {
    match asset {
        Asset::Native => String::new(),
        Asset::Token(token) => token.hex(),
        Asset::Issued(id) => format!("~{id}"),
    }
}

pub fn trace_back(
    flows: &[TxFlow],
    targets: &HashSet<EthAddress>,
    tracked: &HashSet<EthAddress>,
    sinks: &HashSet<EthAddress>,
    openings: &Openings,
    policy: TaintPolicy,
    max_origins: usize,
) -> Backtrace {
    let within: HashSet<EthAddress> = tracked.union(targets).copied().collect();
    let mut candidates: Vec<(EthAddress, usize)> =
        feeders(flows, targets, tracked).into_iter().collect();
    candidates.sort_by(|left, right| {
        right
            .1
            .cmp(&left.1)
            .then_with(|| left.0.hex().cmp(&right.0.hex()))
    });
    let considered = candidates.len();
    candidates.truncate(max_origins);

    let mut received: HashMap<Asset, U256> = HashMap::new();
    for flow in flows {
        for moved in &flow.moves {
            if targets.contains(&moved.to) && !targets.contains(&moved.from) {
                let total = received.entry(moved.asset.clone()).or_default();
                *total = total.saturating_add(moved.amount);
            }
        }
    }

    let mut origins = Vec::new();
    for (candidate, _) in &candidates {
        let owned = tracked.contains(candidate);
        let scope = TaintScope {
            seeds: HashSet::from([*candidate]),
            tracked: within.clone(),
            sinks: sinks
                .iter()
                .filter(|sink| *sink != candidate)
                .copied()
                .collect(),
            owners: if owned {
                HashSet::from([*candidate])
            } else {
                HashSet::new()
            },
            openings: openings.clone(),
            loose: true,
        };
        let traced = trace(
            flows,
            &scope,
            TaintPolicy {
                min_share_bps: 0,
                ..policy
            },
        );
        let mut got: HashMap<Asset, U256> = HashMap::new();
        for moved in traced.moves() {
            if targets.contains(&moved.to) && !targets.contains(&moved.from) {
                let amount = got.entry(moved.asset.clone()).or_default();
                *amount = amount.saturating_add(moved.tainted);
            }
        }
        for (asset, amount) in got {
            if !amount.is_zero() {
                origins.push(Origin {
                    address: *candidate,
                    asset,
                    amount,
                    upstream: !owned,
                });
            }
        }
    }
    origins.sort_by(|left, right| {
        asset_order(&left.asset)
            .cmp(&asset_order(&right.asset))
            .then_with(|| right.amount.cmp(&left.amount))
            .then_with(|| left.address.hex().cmp(&right.address.hex()))
    });

    let seeds: HashSet<EthAddress> = candidates.iter().map(|(address, _)| *address).collect();
    let scope = TaintScope {
        owners: seeds.intersection(tracked).copied().collect(),
        sinks: sinks.difference(&seeds).copied().collect(),
        seeds,
        tracked: within.clone(),
        openings: openings.clone(),
        loose: true,
    };
    let mut traced = trace(flows, &scope, policy);
    traced.moves.retain(|moved| within.contains(&moved.to));

    let mut received: Vec<(Asset, U256)> = received.into_iter().collect();
    received.sort_by_key(|(asset, _)| asset_order(asset));

    Backtrace {
        trace: traced,
        origins,
        received,
        considered,
    }
}

fn significant(amount: U256, tainted: U256, policy: TaintPolicy) -> bool {
    !tainted.is_zero()
        && tainted.saturating_mul(U256::from(FULL_SHARE_BPS))
            >= amount.saturating_mul(U256::from(policy.min_share_bps))
}

struct Settled {
    tainted: Vec<U256>,
    held: HashMap<Key, Holding>,
    inflow: HashMap<Key, Inflow>,
    left: HashMap<Key, Holding>,
    received: HashMap<Key, U256>,
}

fn settle(
    flow: &TxFlow,
    scope: &TaintScope,
    transit: &HashSet<EthAddress>,
    held: &HashMap<Key, Holding>,
    method: TaintMethod,
) -> Settled {
    let mut inflow: HashMap<Key, Inflow> = HashMap::new();
    let mut settled = pass(flow, scope, transit, held, &inflow, method);

    for _ in 0..SETTLE_PASSES {
        if settled.inflow == inflow {
            break;
        }
        inflow = std::mem::take(&mut settled.inflow);
        settled = pass(flow, scope, transit, held, &inflow, method);
    }

    settled
}

fn pass(
    flow: &TxFlow,
    scope: &TaintScope,
    transit: &HashSet<EthAddress>,
    held: &HashMap<Key, Holding>,
    fed: &HashMap<Key, Inflow>,
    method: TaintMethod,
) -> Settled {
    let mut lasting: HashMap<Key, Holding> = HashMap::new();
    let mut fleeting: HashMap<Key, Holding> = HashMap::new();
    let mut inflow: HashMap<Key, Inflow> = HashMap::new();
    let mut received: HashMap<Key, U256> = HashMap::new();
    let mut tainted = Vec::with_capacity(flow.moves.len());

    for moved in &flow.moves {
        let from_key = (moved.from, moved.asset.clone());
        let taken = if transit.contains(&moved.from) {
            method.carry(
                moved.amount,
                passed_through(flow, fed, &moved.from, &moved.asset, Part::Tainted, method),
                passed_through(flow, fed, &moved.from, &moved.asset, Part::Total, method),
            )
        } else if scope.holds(&moved.from) {
            let unseen_tainted = scope.unseen_tainted(&moved.from, &flow.sender);
            lasting
                .entry(from_key)
                .or_insert_with_key(|key| {
                    held.get(key)
                        .cloned()
                        .unwrap_or_else(|| scope.opening(key, method))
                })
                .debit(moved.amount, unseen_tainted, method)
        } else {
            fleeting
                .entry(from_key)
                .or_default()
                .debit(moved.amount, false, method)
        };

        let to_key = (moved.to, moved.asset.clone());
        let given = if scope.receipt_tainted(&moved.to) {
            moved.amount
        } else {
            taken
        };
        if transit.contains(&moved.to) {
            let entry = inflow.entry(to_key).or_default();
            entry.total = entry.total.saturating_add(moved.amount);
            entry.tainted = entry.tainted.saturating_add(given);
        } else if scope.holds(&moved.to) {
            lasting
                .entry(to_key)
                .or_insert_with_key(|key| {
                    held.get(key)
                        .cloned()
                        .unwrap_or_else(|| scope.opening(key, method))
                })
                .credit(moved.amount, given, method);
        } else {
            let got = received.entry(to_key.clone()).or_default();
            *got = got.saturating_add(given);
            fleeting
                .entry(to_key)
                .or_default()
                .credit(moved.amount, given, method);
        }

        tainted.push(taken);
    }

    Settled {
        tainted,
        held: lasting,
        inflow,
        left: fleeting,
        received,
    }
}

#[derive(Clone, Copy)]
enum Part {
    Total,
    Tainted,
}

fn passed_through(
    flow: &TxFlow,
    fed: &HashMap<Key, Inflow>,
    pool: &EthAddress,
    asset: &Asset,
    part: Part,
    method: TaintMethod,
) -> U256 {
    let pick = |inflow: &Inflow| match part {
        Part::Total => inflow.total,
        Part::Tainted => inflow.tainted,
    };

    let converted: Vec<&Conversion> = flow
        .conversions
        .iter()
        .filter(|conversion| conversion.pool == *pool && conversion.asset_out == *asset)
        .collect();

    if converted.is_empty() {
        return fed
            .get(&(*pool, asset.clone()))
            .map(pick)
            .unwrap_or_default();
    }

    converted
        .into_iter()
        .map(|conversion| {
            let Some(inflow) = fed.get(&(*pool, conversion.asset_in.clone())) else {
                return U256::ZERO;
            };
            match part {
                Part::Total => conversion.amount_out,
                Part::Tainted => method.carry(conversion.amount_out, inflow.tainted, inflow.total),
            }
        })
        .fold(U256::ZERO, U256::saturating_add)
}

#[cfg(test)]
mod tests {
    use alloy_primitives::{Bytes, TxHash};
    use domain::eth::{
        EthReceipt, EthTx, PoolInfo, PoolKey, Swap, SwapFamily, TagSource, graph::InteractionKind,
    };

    use super::*;

    const SEED: u8 = 0x51;
    const WETH: u8 = 0xee;
    const USDC: u8 = 0xc0;

    fn address(last_byte: u8) -> EthAddress {
        EthAddress::from([last_byte; 20])
    }

    fn usdc() -> Asset {
        Asset::Token(address(USDC))
    }

    fn weth() -> Asset {
        Asset::Token(address(WETH))
    }

    fn tx(block: u64, hash: u8, sender: u8, to: u8, value: u64, data: &'static [u8]) -> EthTx {
        EthTx::builder()
            .tx_hash(TxHash::with_last_byte(hash))
            .block_number(block)
            .timestamp(block * 12)
            .amount(U256::from(value))
            .from(address(sender))
            .to(address(to))
            .data(Bytes::from_static(data))
            .build()
    }

    fn moved(asset: Asset, from: u8, to: u8, amount: u64) -> Move {
        Move {
            slot: 0,
            kind: MoveKind::Transfer,
            asset,
            from: address(from),
            to: address(to),
            amount: U256::from(amount),
        }
    }

    fn flow(block: u64, hash: u8, sender: u8, moves: Vec<Move>) -> TxFlow {
        TxFlow {
            meta: TxMeta::from(&tx(block, hash, sender, 0x99, 0, &[])),
            sender: address(sender),
            moves,
            conversions: Vec::new(),
        }
    }

    fn swapping(mut flow: TxFlow, pool: u8, asset_in: Asset, asset_out: Asset, out: u64) -> TxFlow {
        flow.conversions.push(Conversion {
            slot: 7,
            pool: address(pool),
            asset_in,
            asset_out,
            amount_out: U256::from(out),
        });
        flow
    }

    fn scope(tracked: &[u8]) -> TaintScope {
        TaintScope {
            seeds: HashSet::from([address(SEED)]),
            tracked: tracked.iter().copied().map(address).collect(),
            ..TaintScope::default()
        }
    }

    fn set(bytes: &[u8]) -> HashSet<EthAddress> {
        bytes.iter().copied().map(address).collect()
    }

    fn origin_of(back: &Backtrace, who: u8) -> U256 {
        back.origins()
            .iter()
            .filter(|origin| *origin.address() == address(who))
            .map(Origin::amount)
            .fold(U256::ZERO, U256::saturating_add)
    }

    const TARGET: u8 = 0x7a;

    #[test]
    fn upstream_walks_back_one_layer_at_a_time() {
        let flows = vec![
            flow(1, 1, 0x0a, vec![moved(usdc(), 0x0a, 0x0c, 100)]),
            flow(2, 2, 0x0b, vec![moved(usdc(), 0x0b, 0x0c, 100)]),
            flow(3, 3, 0x0c, vec![moved(usdc(), 0x0c, TARGET, 100)]),
        ];

        assert_eq!(
            upstream(&flows, &set(&[TARGET]), &HashSet::new()),
            vec![address(0x0c)]
        );
        assert_eq!(
            upstream(&flows, &set(&[TARGET]), &set(&[0x0c])),
            vec![address(0x0a), address(0x0b)]
        );
    }

    #[test]
    fn a_mixed_balance_splits_the_sources_pro_rata() {
        let flows = vec![
            flow(1, 1, 0x0a, vec![moved(usdc(), 0x0a, 0x0c, 100)]),
            flow(2, 2, 0x0b, vec![moved(usdc(), 0x0b, 0x0c, 300)]),
            flow(3, 3, 0x0c, vec![moved(usdc(), 0x0c, TARGET, 200)]),
        ];

        let back = trace_back(
            &flows,
            &set(&[TARGET]),
            &set(&[0x0c]),
            &HashSet::new(),
            &Openings::new(),
            everything(),
            16,
        );

        assert_eq!(origin_of(&back, 0x0a), U256::from(50));
        assert_eq!(origin_of(&back, 0x0b), U256::from(150));
        assert_eq!(origin_of(&back, 0x0c), U256::ZERO);
        assert_eq!(back.received(), &[(usdc(), U256::from(200))]);
        assert!(
            back.trace()
                .moves()
                .iter()
                .any(|moved| *moved.to() == address(TARGET))
        );
    }

    #[test]
    fn money_that_arrives_after_the_payment_is_not_a_source() {
        let flows = vec![
            flow(1, 1, 0x0c, vec![moved(usdc(), 0x0c, TARGET, 100)]),
            flow(2, 2, 0x0a, vec![moved(usdc(), 0x0a, 0x0c, 100)]),
        ];

        assert!(upstream(&flows, &set(&[TARGET]), &set(&[0x0c])).is_empty());
        let back = trace_back(
            &flows,
            &set(&[TARGET]),
            &set(&[0x0c]),
            &HashSet::new(),
            &Openings::new(),
            everything(),
            16,
        );

        assert_eq!(origin_of(&back, 0x0a), U256::ZERO);
        assert_eq!(origin_of(&back, 0x0c), U256::from(100));
        assert!(back.origins().iter().all(|origin| !origin.upstream()));
    }

    #[test]
    fn a_sink_is_a_source_but_does_not_pass_older_funds_through() {
        let flows = vec![
            flow(1, 1, 0x0a, vec![moved(usdc(), 0x0a, 0x0e, 100)]),
            flow(2, 2, 0x0e, vec![moved(usdc(), 0x0e, TARGET, 100)]),
        ];

        let back = trace_back(
            &flows,
            &set(&[TARGET]),
            &HashSet::new(),
            &set(&[0x0e]),
            &Openings::new(),
            everything(),
            16,
        );

        assert_eq!(origin_of(&back, 0x0e), U256::from(100));
        assert_eq!(origin_of(&back, 0x0a), U256::ZERO);
    }

    #[test]
    fn only_the_busiest_sources_are_followed() {
        let flows = vec![
            flow(1, 1, 0x0a, vec![moved(usdc(), 0x0a, TARGET, 10)]),
            flow(2, 2, 0x0b, vec![moved(usdc(), 0x0b, TARGET, 10)]),
            flow(3, 3, 0x0b, vec![moved(usdc(), 0x0b, TARGET, 10)]),
        ];

        let back = trace_back(
            &flows,
            &set(&[TARGET]),
            &HashSet::new(),
            &HashSet::new(),
            &Openings::new(),
            everything(),
            1,
        );

        assert_eq!(back.considered(), 2);
        assert_eq!(origin_of(&back, 0x0b), U256::from(20));
        assert_eq!(origin_of(&back, 0x0a), U256::ZERO);
    }

    fn everything() -> TaintPolicy {
        TaintPolicy {
            min_share_bps: 0,
            ..TaintPolicy::default()
        }
    }

    fn tainted_to(trace: &TaintTrace, to: u8) -> U256 {
        trace
            .moves()
            .iter()
            .filter(|moved| *moved.to() == address(to))
            .map(TaintedMove::tainted)
            .fold(U256::ZERO, U256::saturating_add)
    }

    #[test]
    fn share_takes_the_proportional_part() {
        assert_eq!(
            share(U256::from(100), U256::from(1), U256::from(4)),
            U256::from(25)
        );
        assert_eq!(
            share(U256::from(100), U256::from(9), U256::from(4)),
            U256::from(100)
        );
        assert_eq!(share(U256::from(100), U256::ZERO, U256::ZERO), U256::ZERO);
        assert_eq!(
            share(U256::MAX, U256::MAX - U256::from(1), U256::MAX),
            U256::MAX - U256::from(1)
        );
    }

    #[test]
    fn a_mixed_balance_passes_on_its_tainted_share() {
        let flows = vec![
            flow(1, 1, 0x0c, vec![moved(usdc(), 0x0c, 0x0a, 100)]),
            flow(2, 2, SEED, vec![moved(usdc(), SEED, 0x0a, 100)]),
            flow(3, 3, 0x0a, vec![moved(usdc(), 0x0a, 0x0b, 100)]),
        ];

        let trace = trace(&flows, &scope(&[SEED, 0x0a]), everything());

        assert_eq!(tainted_to(&trace, 0x0b), U256::from(50));
        assert_eq!(trace.held().len(), 1);
        assert_eq!(trace.held()[0].2.tainted(), U256::from(50));
    }

    #[test]
    fn money_sent_before_the_theft_stays_clean() {
        let flows = vec![
            flow(1, 1, 0x0a, vec![moved(usdc(), 0x0a, 0x0b, 100)]),
            flow(2, 2, SEED, vec![moved(usdc(), SEED, 0x0a, 100)]),
        ];

        let trace = trace(&flows, &scope(&[SEED, 0x0a]), everything());

        assert_eq!(tainted_to(&trace, 0x0b), U256::ZERO);
        assert_eq!(tainted_to(&trace, 0x0a), U256::from(100));
    }

    #[test]
    fn an_untracked_holder_passes_taint_only_within_the_same_tx() {
        let flows = vec![
            flow(1, 1, SEED, vec![moved(usdc(), SEED, 0x0a, 100)]),
            flow(2, 2, 0x0a, vec![moved(usdc(), 0x0a, 0x0b, 100)]),
            flow(
                3,
                3,
                SEED,
                vec![moved(usdc(), SEED, 0x0c, 10), moved(usdc(), 0x0c, 0x0d, 10)],
            ),
        ];

        let trace = trace(&flows, &scope(&[SEED]), everything());

        assert_eq!(tainted_to(&trace, 0x0b), U256::ZERO);
        assert_eq!(tainted_to(&trace, 0x0d), U256::from(10));
        let reached: HashSet<EthAddress> = trace.reached(&scope(&[SEED])).collect();
        assert_eq!(reached, HashSet::from([address(0x0a), address(0x0d)]));
    }

    #[test]
    fn a_swap_converts_taint_even_when_the_pool_pays_first() {
        let swap = swapping(
            flow(
                2,
                2,
                0x0a,
                vec![
                    moved(weth(), 0x70, 0x0a, 1),
                    moved(usdc(), 0x0a, 0x70, 3000),
                ],
            ),
            0x70,
            usdc(),
            weth(),
            1,
        );
        let flows = vec![
            flow(1, 1, SEED, vec![moved(usdc(), SEED, 0x0a, 3000)]),
            swap,
            flow(3, 3, 0x0a, vec![moved(weth(), 0x0a, 0x0b, 1)]),
        ];

        let trace = trace(&flows, &scope(&[SEED, 0x0a]), everything());

        assert_eq!(tainted_to(&trace, 0x0b), U256::from(1));
        assert!(trace.transit().contains(&address(0x70)));
        assert_eq!(trace.swaps().len(), 1);
    }

    #[test]
    fn a_half_tainted_swap_pays_out_half_tainted() {
        let swap = swapping(
            flow(
                2,
                2,
                0x0a,
                vec![
                    moved(usdc(), 0x0a, 0x70, 4000),
                    moved(weth(), 0x70, 0x0a, 2),
                ],
            ),
            0x70,
            usdc(),
            weth(),
            2,
        );
        let flows = vec![
            flow(1, 1, SEED, vec![moved(usdc(), SEED, 0x0a, 2000)]),
            flow(1, 0, 0x0c, vec![moved(usdc(), 0x0c, 0x0a, 2000)]),
            swap,
        ];

        let trace = trace(&flows, &scope(&[SEED, 0x0a]), everything());

        let weth_back = trace
            .moves()
            .iter()
            .find(|moved| *moved.from() == address(0x70))
            .map(TaintedMove::tainted);
        assert_eq!(weth_back, Some(U256::from(1)));
    }

    #[test]
    fn a_pool_does_not_keep_taint_for_later_traders() {
        let flows = vec![
            flow(1, 1, SEED, vec![moved(usdc(), SEED, 0x70, 100)]),
            swapping(
                flow(2, 2, 0x0c, vec![moved(usdc(), 0x70, 0x0c, 100)]),
                0x70,
                weth(),
                usdc(),
                100,
            ),
        ];

        let trace = trace(&flows, &scope(&[SEED]), everything());

        assert_eq!(tainted_to(&trace, 0x0c), U256::ZERO);
    }

    #[test]
    fn a_forged_transfer_from_a_seed_carries_nothing() {
        let flows = vec![flow(
            1,
            1,
            0x66,
            vec![moved(Asset::Token(address(0x67)), SEED, 0x0b, 1_000_000)],
        )];

        let trace = trace(&flows, &scope(&[SEED]), everything());

        assert_eq!(tainted_to(&trace, 0x0b), U256::ZERO);
    }

    #[test]
    fn a_seed_spends_its_own_balance_as_tainted() {
        let flows = vec![flow(1, 1, SEED, vec![moved(usdc(), SEED, 0x0b, 500)])];

        let trace = trace(&flows, &scope(&[SEED]), everything());

        assert_eq!(tainted_to(&trace, 0x0b), U256::from(500));
    }

    #[test]
    fn a_sink_does_not_pass_taint_on_later() {
        let mut scope = scope(&[SEED, 0x0a]);
        scope.sinks.insert(address(0x0a));
        let flows = vec![
            flow(1, 1, SEED, vec![moved(usdc(), SEED, 0x0a, 100)]),
            flow(2, 2, 0x0a, vec![moved(usdc(), 0x0a, 0x0b, 100)]),
        ];

        let trace = trace(&flows, &scope, everything());

        assert_eq!(tainted_to(&trace, 0x0b), U256::ZERO);
        assert_eq!(trace.reached(&scope).count(), 0);
    }

    #[test]
    fn a_small_share_is_dropped_by_the_threshold() {
        let flows = vec![
            flow(1, 1, 0x0c, vec![moved(usdc(), 0x0c, 0x0a, 990)]),
            flow(2, 2, SEED, vec![moved(usdc(), SEED, 0x0a, 10)]),
            flow(3, 3, 0x0a, vec![moved(usdc(), 0x0a, 0x0b, 1000)]),
        ];

        let trace = trace(
            &flows,
            &scope(&[SEED, 0x0a]),
            TaintPolicy {
                min_share_bps: 500,
                ..TaintPolicy::default()
            },
        );

        assert_eq!(tainted_to(&trace, 0x0b), U256::ZERO);
        assert_eq!(tainted_to(&trace, 0x0a), U256::from(10));
    }

    #[test]
    fn within_a_block_the_receipt_goes_before_the_spend() {
        let mut flows = vec![
            flow(5, 1, 0x0a, vec![moved(usdc(), 0x0a, 0x0b, 100)]),
            flow(5, 2, SEED, vec![moved(usdc(), SEED, 0x0a, 100)]),
            flow(4, 3, 0x0c, vec![moved(usdc(), 0x0c, 0x0d, 1)]),
        ];

        order(&mut flows);

        let hashes: Vec<u8> = flows
            .iter()
            .map(|flow| flow.meta().tx_hash().0[31])
            .collect();
        assert_eq!(hashes, vec![3, 2, 1]);
        let trace = trace(&flows, &scope(&[SEED, 0x0a]), everything());
        assert_eq!(tainted_to(&trace, 0x0b), U256::from(100));
    }

    fn log(address: EthAddress, topics: Vec<B256>, amount: u64) -> EthLog {
        EthLog::new(
            address,
            topics,
            Bytes::from(U256::from(amount).to_be_bytes::<32>().to_vec()),
        )
    }

    fn word(byte: u8) -> B256 {
        address(byte).address().into_word()
    }

    #[test]
    fn a_router_unwrap_pays_the_sender_in_native() {
        let router = 0x40;
        let pair = 0x70;
        let receipt = EthReceipt::new(
            true,
            None,
            vec![
                log(
                    address(USDC),
                    vec![TRANSFER_TOPIC, word(0x0a), word(pair)],
                    3000,
                ),
                log(
                    address(WETH),
                    vec![TRANSFER_TOPIC, word(pair), word(router)],
                    1,
                ),
                log(address(WETH), vec![WITHDRAWAL_TOPIC, word(router)], 1),
            ],
        );
        let pool = PoolInfo::new(
            PoolKey::new(address(pair), None),
            SwapFamily::UniswapV2,
            "uniswap_v2".to_owned(),
            vec![address(USDC), address(WETH)],
            Some(3000),
            None,
            TagSource::heuristic("test", 1),
        );
        let swap = Interaction::new(
            receipt.clone(),
            InteractionKind::ContractInteraction {
                contract_address: address(router),
                interactor: address(0x0a),
                contract_interaction_type: ContractAction::Swap(Swap::new(
                    pool,
                    address(USDC),
                    U256::from(3000),
                    address(WETH),
                    U256::from(1),
                )),
            },
        );
        let interactions = vec![
            Interaction::new(receipt.clone(), InteractionKind::Protocol),
            Interaction::new(receipt.clone(), InteractionKind::Protocol),
            swap,
        ];
        let mined = MinedTx::new(
            tx(2, 2, 0x0a, router, 0, &[0x18, 0xcb, 0xaf, 0xe5]),
            receipt,
        );
        let swap_flow = TxFlow::read(&mined, &interactions, Some(&address(WETH)))
            .expect("a successful tx reads into a flow");
        let flows = vec![
            flow(1, 1, SEED, vec![moved(usdc(), SEED, 0x0a, 3000)]),
            swap_flow,
            flow(
                3,
                3,
                0x0a,
                vec![Move {
                    kind: MoveKind::Value,
                    ..moved(Asset::Native, 0x0a, 0x0b, 1)
                }],
            ),
        ];

        let trace = trace(&flows, &scope(&[SEED, 0x0a]), everything());

        let payout = trace
            .moves()
            .iter()
            .find(|moved| moved.kind() == MoveKind::Payout)
            .expect("the router pays the sender");
        assert_eq!(*payout.to(), address(0x0a));
        assert_eq!(payout.tainted(), U256::from(1));
        assert!(payout.source().is_some());
        assert_eq!(tainted_to(&trace, 0x0b), U256::from(1));
        assert_eq!(trace.swaps().len(), 1);
        assert_eq!(trace.swaps()[0].slot, 2);
    }

    #[test]
    fn known_inner_moves_replace_the_guessed_payout() {
        let router = 0x55;
        let withdrawal = EthLog::new(
            address(WETH),
            vec![WITHDRAWAL_TOPIC, address(router).address().into_word()],
            Bytes::from(U256::from(5).to_be_bytes::<32>().to_vec()),
        );
        let receipt = EthReceipt::new(true, None, vec![withdrawal]);
        let native = |step: NativeTransfer| {
            Interaction::new(receipt.clone(), InteractionKind::NativeTransfer(step))
        };
        let interactions = vec![
            native(NativeTransfer::inner(
                address(WETH),
                address(router),
                U256::from(5),
            )),
            native(NativeTransfer::inner(
                address(router),
                address(0x0b),
                U256::from(5),
            )),
        ];
        let mined = MinedTx::new(tx(1, 1, SEED, router, 0, &[1, 2, 3, 4]), receipt.clone());

        let flow = TxFlow::read(&mined, &interactions, Some(&address(WETH))).unwrap();
        assert!(!flow.moves.iter().any(|step| step.kind == MoveKind::Payout));
        let natives: Vec<_> = flow
            .moves
            .iter()
            .filter(|step| step.asset == Asset::Native)
            .map(|step| (step.from, step.to, step.slot))
            .collect();
        assert_eq!(natives.len(), 2);
        assert_eq!(natives[1], (address(router), address(0x0b), 1));
    }

    #[test]
    fn mainnet_knows_its_wrapped_ether() {
        assert!(wrapped_native(1).is_some());
        assert!(wrapped_native(31337).is_none());
    }

    #[test]
    fn a_failed_tx_moves_nothing() {
        let mined = MinedTx::new(
            tx(1, 1, SEED, 0x0b, 5, &[]),
            EthReceipt::new(false, None, Vec::new()),
        );

        assert!(TxFlow::read(&mined, &[], None).is_none());
    }

    #[test]
    fn a_plain_value_transfer_keeps_the_first_slot() {
        let mined = MinedTx::new(
            tx(1, 1, SEED, 0x0b, 5, &[]),
            EthReceipt::new(true, None, Vec::new()),
        );

        let flow = TxFlow::read(&mined, &[], None).expect("a plain transfer reads");

        assert_eq!(flow.moves.len(), 1);
        assert_eq!(flow.moves[0].slot, 0);
        assert_eq!(flow.moves[0].kind, MoveKind::Value);
    }

    fn mixed() -> Vec<TxFlow> {
        vec![
            flow(1, 1, 0x0c, vec![moved(usdc(), 0x0c, 0x0a, 100)]),
            flow(2, 2, SEED, vec![moved(usdc(), SEED, 0x0a, 100)]),
            flow(3, 3, 0x0a, vec![moved(usdc(), 0x0a, 0x0b, 100)]),
        ]
    }

    fn by(method: TaintMethod) -> U256 {
        let policy = TaintPolicy {
            min_share_bps: 0,
            method,
        };
        tainted_to(&trace(&mixed(), &scope(&[0x0a]), policy), 0x0b)
    }

    #[test]
    fn the_methods_disagree_on_a_mixed_balance() {
        assert_eq!(by(TaintMethod::Haircut), U256::from(50));
        assert_eq!(by(TaintMethod::Fifo), U256::ZERO);
        assert_eq!(by(TaintMethod::Poison), U256::from(100));
    }

    #[test]
    fn fifo_spends_the_oldest_lots_first() {
        let mut held = Holding::default();
        let fifo = TaintMethod::Fifo;
        held.credit(U256::from(30), U256::from(30), fifo);
        held.credit(U256::from(70), U256::ZERO, fifo);

        assert_eq!(held.debit(U256::from(20), false, fifo), U256::from(20));
        assert_eq!(held.debit(U256::from(40), false, fifo), U256::from(10));
        assert_eq!(held.debit(U256::from(40), false, fifo), U256::ZERO);
        assert_eq!(held.total(), U256::ZERO);
    }

    #[test]
    fn an_opening_balance_dilutes_the_taint() {
        let flows = vec![
            flow(1, 1, SEED, vec![moved(usdc(), SEED, 0x0a, 100)]),
            flow(2, 2, 0x0a, vec![moved(usdc(), 0x0a, 0x0b, 100)]),
        ];
        let blind = trace(&flows, &scope(&[0x0a]), everything());
        assert_eq!(tainted_to(&blind, 0x0b), U256::from(100));

        let mut known = scope(&[0x0a]);
        known
            .openings
            .insert((address(0x0a), usdc()), U256::from(900));
        let seen = trace(&flows, &known, everything());
        assert_eq!(tainted_to(&seen, 0x0b), U256::from(10));
        assert_eq!(seen.held()[0].2.tainted(), U256::from(90));
    }

    #[test]
    fn an_opening_balance_is_a_source_of_its_own() {
        let flows = vec![
            flow(1, 1, 0x0a, vec![moved(usdc(), 0x0a, 0x0c, 100)]),
            flow(2, 2, 0x0c, vec![moved(usdc(), 0x0c, TARGET, 100)]),
        ];
        let openings = Openings::from([((address(0x0c), usdc()), U256::from(300))]);
        let back = trace_back(
            &flows,
            &set(&[TARGET]),
            &set(&[0x0c]),
            &HashSet::new(),
            &openings,
            everything(),
            16,
        );

        assert_eq!(origin_of(&back, 0x0a), U256::from(25));
        assert_eq!(origin_of(&back, 0x0c), U256::from(75));
    }

    #[test]
    fn landed_taint_adds_up_to_what_left_the_seed() {
        let flows = vec![
            flow(1, 1, SEED, vec![moved(usdc(), SEED, 0x0a, 100)]),
            flow(2, 2, 0x0a, vec![moved(usdc(), 0x0a, 0x0b, 60)]),
        ];
        let traced = trace(&flows, &scope(&[0x0a]), everything());
        let landed: U256 = traced
            .landed()
            .iter()
            .map(|landing| landing.tainted)
            .fold(U256::ZERO, U256::saturating_add);
        assert_eq!(landed, U256::from(60));
        assert_eq!(traced.held()[0].2.tainted(), U256::from(40));
    }
}

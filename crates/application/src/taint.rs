use std::{
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    sync::Arc,
    thread,
};

use alloy_primitives::{U256, U512};

use domain::{
    chain::{Bucket, ChainAsset, TxRef},
    eth::TagSource,
};

pub const SYNTHETIC_SLOT: u32 = 1 << 31;
pub const FULL_SHARE_BPS: u64 = 10_000;
const SETTLE_PASSES: usize = 6;

pub type Asset = ChainAsset;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Moment {
    pub tx: TxRef,
    pub height: u64,
    pub time: u64,
}

impl Moment {
    fn clock(&self) -> (u64, u64) {
        (self.time, self.height)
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
    pub slot: u32,
    pub kind: MoveKind,
    pub asset: Asset,
    pub from: Bucket,
    pub to: Bucket,
    pub amount: U256,
}

#[derive(Clone, Debug)]
pub struct Conversion {
    pub slot: u32,
    pub pool: Bucket,
    pub asset_in: Asset,
    pub asset_out: Asset,
    pub amount_out: U256,
}

#[derive(Clone, Debug)]
pub struct TxFlow {
    pub meta: Moment,
    pub senders: Vec<Bucket>,
    pub moves: Vec<Move>,
    pub conversions: Vec<Conversion>,
}

impl TxFlow {
    pub fn meta(&self) -> &Moment {
        &self.meta
    }

    pub fn pools(&self) -> impl Iterator<Item = &Bucket> {
        self.conversions.iter().map(|conversion| &conversion.pool)
    }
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
    pub seeds: HashSet<Bucket>,
    pub tracked: Arc<HashSet<Bucket>>,
    pub sinks: Arc<HashSet<Bucket>>,
    pub passable: Option<Bucket>,
    pub owners: HashSet<Bucket>,
    pub openings: Arc<Openings>,
    pub loose: bool,
}

impl TaintScope {
    fn holds(&self, address: &Bucket) -> bool {
        (self.tracked.contains(address) || self.seeds.contains(address))
            && (self.passable.as_ref() == Some(address) || !self.sinks.contains(address))
    }

    fn unseen_tainted(&self, from: &Bucket, senders: &[Bucket]) -> bool {
        self.seeds.contains(from) && (self.loose || senders.contains(from))
    }

    fn receipt_tainted(&self, to: &Bucket) -> bool {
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
    meta: Moment,
    slot: u32,
    kind: MoveKind,
    asset: Asset,
    from: Bucket,
    to: Bucket,
    amount: U256,
    tainted: U256,
}

impl TaintedMove {
    pub fn meta(&self) -> &Moment {
        &self.meta
    }

    pub fn tx(&self) -> &TxRef {
        &self.meta.tx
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

    pub fn from(&self) -> &Bucket {
        &self.from
    }

    pub fn to(&self) -> &Bucket {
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
    pub meta: Moment,
    pub slot: u32,
    pub pool: Bucket,
}

#[derive(Debug, Default)]
pub struct TaintTrace {
    moves: Vec<TaintedMove>,
    swaps: Vec<SwapThrough>,
    held: Vec<(Bucket, Asset, Holding)>,
    transit: Arc<HashSet<Bucket>>,
    stranded: Vec<Bucket>,
    landed: Vec<Landing>,
}

#[derive(Clone, Debug)]
pub struct Landing {
    pub address: Bucket,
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

    pub fn held(&self) -> &[(Bucket, Asset, Holding)] {
        &self.held
    }

    pub fn landed(&self) -> &[Landing] {
        &self.landed
    }

    pub fn transit(&self) -> &HashSet<Bucket> {
        &self.transit
    }

    pub fn reached<'a>(&'a self, scope: &'a TaintScope) -> impl Iterator<Item = Bucket> + 'a {
        self.stranded.iter().copied().filter(move |to| {
            !scope.tracked.contains(to)
                && !scope.seeds.contains(to)
                && !scope.sinks.contains(to)
                && !self.transit.contains(to)
                && !to.is_nowhere()
                && !to.is_bridge()
        })
    }
}

type Key = (Bucket, Asset);

pub type Openings = HashMap<(Bucket, Asset), U256>;

pub fn spending(flows: &[TxFlow], tracked: &HashSet<Bucket>) -> HashMap<Key, usize> {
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
    let transit: HashSet<Bucket> = flows.iter().flat_map(TxFlow::pools).copied().collect();
    flows.sort_by(|left, right| {
        let key = |flow: &TxFlow| (flow.meta.clock(), flow.meta.tx);
        key(left).cmp(&key(right))
    });

    let mut ordered = Vec::with_capacity(flows.len());
    let mut rest = std::mem::take(flows).into_iter().peekable();
    while let Some(first) = rest.next() {
        let block = (first.meta.tx.chain(), first.meta.height);
        let mut same = vec![first];
        while let Some(next) =
            rest.next_if(|flow| (flow.meta.tx.chain(), flow.meta.height) == block)
        {
            same.push(next);
        }
        ordered.extend(order_block(same, &transit));
    }
    *flows = ordered;
}

fn order_block(flows: Vec<TxFlow>, transit: &HashSet<Bucket>) -> Vec<TxFlow> {
    if flows.len() < 2 {
        return flows;
    }

    let holders = |pick: fn(&Move) -> Bucket| -> Vec<HashSet<Bucket>> {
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

fn transit_of(flows: &[TxFlow]) -> Arc<HashSet<Bucket>> {
    Arc::new(flows.iter().flat_map(TxFlow::pools).copied().collect())
}

pub fn trace(flows: &[TxFlow], scope: &TaintScope, policy: TaintPolicy) -> TaintTrace {
    trace_through(flows, transit_of(flows), scope, policy)
}

#[derive(Default)]
struct Order {
    asset: Option<Asset>,
    inflow: Inflow,
    first: u64,
    last: u64,
    left: bool,
}

fn trace_through(
    flows: &[TxFlow],
    transit: Arc<HashSet<Bucket>>,
    scope: &TaintScope,
    policy: TaintPolicy,
) -> TaintTrace {
    let mut held: HashMap<Key, Holding> = HashMap::new();
    let mut moves = Vec::new();
    let mut swaps = Vec::new();
    let mut stranded: HashSet<Bucket> = HashSet::new();
    let mut landed: HashMap<Key, Landing> = HashMap::new();
    let mut orders: HashMap<Bucket, Order> = HashMap::new();

    for flow in flows {
        let ground = Ground {
            scope,
            transit: &transit,
            held: &held,
            orders: &orders,
            method: policy.method,
        };
        let settled = settle(flow, &ground);
        for (key, holding) in settled.held {
            held.insert(key, holding);
        }
        for (key, left) in &settled.left {
            if !left.tainted.is_zero() {
                let at = flow.meta.time;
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
            if moved.from.is_bridge() {
                orders.entry(moved.from).or_default().left = true;
            }
            if moved.to.is_bridge() {
                let order = orders.entry(moved.to).or_insert_with(|| Order {
                    first: flow.meta.time,
                    ..Order::default()
                });
                order.asset.get_or_insert_with(|| moved.asset.clone());
                order.last = flow.meta.time;
                order.inflow.total = order.inflow.total.saturating_add(moved.amount);
                order.inflow.tainted = order.inflow.tainted.saturating_add(tainted);
            }
            if !significant(moved.amount, tainted, policy) {
                continue;
            }
            moves.push(TaintedMove {
                meta: flow.meta,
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
                    meta: flow.meta,
                    slot: conversion.slot,
                    pool: conversion.pool,
                });
            }
        }
    }

    for (bridge, order) in orders {
        if let Some(asset) = order.asset
            && !order.left
            && !order.inflow.tainted.is_zero()
        {
            landed.insert(
                (bridge, asset.clone()),
                Landing {
                    address: bridge,
                    asset,
                    tainted: order.inflow.tainted,
                    first: order.first,
                    last: order.last,
                },
            );
        }
    }

    let mut held: Vec<(Bucket, Asset, Holding)> = held
        .into_iter()
        .filter(|(_, holding)| !holding.tainted.is_zero())
        .map(|((address, asset), holding)| (address, asset, holding))
        .collect();
    held.sort_by_key(|(address, _, _)| *address);
    let mut stranded: Vec<Bucket> = stranded.into_iter().collect();
    stranded.sort();
    let mut landed: Vec<Landing> = landed.into_values().collect();
    landed.sort_by_key(|landing| (landing.address, landing.asset.clone()));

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
    address: Bucket,
    asset: Asset,
    amount: U256,
    upstream: bool,
}

impl Origin {
    pub fn address(&self) -> &Bucket {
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
    targets: &HashSet<Bucket>,
    tracked: &HashSet<Bucket>,
) -> HashMap<Bucket, (u64, u64)> {
    let mut deadlines: HashMap<Bucket, (u64, u64)> = targets
        .iter()
        .map(|address| (*address, (u64::MAX, u64::MAX)))
        .collect();
    for _ in 0..DEADLINE_PASSES {
        let mut changed = false;
        for flow in flows {
            let block = flow.meta.clock();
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
    targets: &HashSet<Bucket>,
    tracked: &HashSet<Bucket>,
) -> HashMap<Bucket, usize> {
    let transit: HashSet<Bucket> = flows.iter().flat_map(TxFlow::pools).copied().collect();
    let deadlines = deadlines(flows, targets, tracked);
    let mut fed: HashMap<Bucket, usize> = HashMap::new();
    for flow in flows {
        let block = flow.meta.clock();
        for moved in &flow.moves {
            let Some(deadline) = deadlines.get(&moved.to) else {
                continue;
            };
            if block > *deadline
                || targets.contains(&moved.from)
                || transit.contains(&moved.from)
                || moved.from.is_nowhere()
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
    targets: &HashSet<Bucket>,
    tracked: &HashSet<Bucket>,
) -> Vec<Bucket> {
    let mut found: Vec<Bucket> = feeders(flows, targets, tracked)
        .into_keys()
        .filter(|address| !tracked.contains(address))
        .collect();
    found.sort();
    found
}

#[derive(Clone, Debug)]
pub struct Upstream {
    pub targets: Arc<HashSet<Bucket>>,
    pub tracked: Arc<HashSet<Bucket>>,
    pub sinks: Arc<HashSet<Bucket>>,
    pub openings: Arc<Openings>,
    pub policy: TaintPolicy,
    pub max_origins: usize,
}

impl Upstream {
    fn scope(&self, within: &Arc<HashSet<Bucket>>, candidate: Bucket) -> TaintScope {
        TaintScope {
            seeds: HashSet::from([candidate]),
            tracked: within.clone(),
            sinks: self.sinks.clone(),
            passable: Some(candidate),
            owners: if self.tracked.contains(&candidate) {
                HashSet::from([candidate])
            } else {
                HashSet::new()
            },
            openings: self.openings.clone(),
            loose: true,
        }
    }

    fn origins(
        &self,
        flows: &[TxFlow],
        transit: &Arc<HashSet<Bucket>>,
        within: &Arc<HashSet<Bucket>>,
        candidate: Bucket,
    ) -> Vec<Origin> {
        let traced = trace_through(
            flows,
            transit.clone(),
            &self.scope(within, candidate),
            TaintPolicy {
                min_share_bps: 0,
                ..self.policy
            },
        );
        let mut got: HashMap<&Asset, U256> = HashMap::new();
        for moved in traced.moves() {
            if self.targets.contains(&moved.to) && !self.targets.contains(&moved.from) {
                let amount = got.entry(&moved.asset).or_default();
                *amount = amount.saturating_add(moved.tainted);
            }
        }
        got.into_iter()
            .filter(|(_, amount)| !amount.is_zero())
            .map(|(asset, amount)| Origin {
                address: candidate,
                asset: asset.clone(),
                amount,
                upstream: !self.tracked.contains(&candidate) || candidate.is_bridge(),
            })
            .collect()
    }
}

fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let workers = thread::available_parallelism()
        .map_or(1, usize::from)
        .div_ceil(2)
        .min(items.len());
    if workers < 2 {
        return items.iter().map(work).collect();
    }
    let work = &work;
    thread::scope(|scope| {
        let running: Vec<_> = (0..workers)
            .map(|worker| {
                scope.spawn(move || {
                    items
                        .iter()
                        .enumerate()
                        .skip(worker)
                        .step_by(workers)
                        .map(|(index, item)| (index, work(item)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut done: Vec<(usize, R)> = Vec::with_capacity(items.len());
        for worker in running {
            match worker.join() {
                Ok(found) => done.extend(found),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        done.sort_by_key(|(index, _)| *index);
        done.into_iter().map(|(_, found)| found).collect()
    })
}

pub fn trace_back(flows: &[TxFlow], upstream: &Upstream) -> Backtrace {
    let Upstream {
        targets,
        tracked,
        sinks,
        ..
    } = upstream;
    let within: Arc<HashSet<Bucket>> = Arc::new(tracked.union(targets).copied().collect());
    let paid: HashSet<Bucket> = flows
        .iter()
        .flat_map(|flow| &flow.moves)
        .filter(|moved| moved.to.is_bridge())
        .map(|moved| moved.to)
        .collect();
    let mut candidates: Vec<(Bucket, usize)> = feeders(flows, targets, tracked)
        .into_iter()
        .filter(|(candidate, _)| !paid.contains(candidate))
        .collect();
    candidates.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
    let considered = candidates.len();
    candidates.truncate(upstream.max_origins);

    let mut received: HashMap<Asset, U256> = HashMap::new();
    for flow in flows {
        for moved in &flow.moves {
            if targets.contains(&moved.to) && !targets.contains(&moved.from) {
                let total = received.entry(moved.asset.clone()).or_default();
                *total = total.saturating_add(moved.amount);
            }
        }
    }

    let transit = transit_of(flows);
    let mut origins: Vec<Origin> = in_parallel(&candidates, |(candidate, _)| {
        upstream.origins(flows, &transit, &within, *candidate)
    })
    .into_iter()
    .flatten()
    .collect();
    origins.sort_by(|left, right| {
        left.asset
            .cmp(&right.asset)
            .then_with(|| right.amount.cmp(&left.amount))
            .then_with(|| left.address.cmp(&right.address))
    });

    let seeds: HashSet<Bucket> = candidates.iter().map(|(address, _)| *address).collect();
    let scope = TaintScope {
        owners: seeds.intersection(tracked).copied().collect(),
        sinks: Arc::new(sinks.difference(&seeds).copied().collect()),
        passable: None,
        seeds,
        tracked: within.clone(),
        openings: upstream.openings.clone(),
        loose: true,
    };
    let mut traced = trace_through(flows, transit, &scope, upstream.policy);
    traced
        .moves
        .retain(|moved| within.contains(&moved.to) || moved.to.is_bridge());

    let mut received: Vec<(Asset, U256)> = received.into_iter().collect();
    received.sort();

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

struct Ground<'a> {
    scope: &'a TaintScope,
    transit: &'a HashSet<Bucket>,
    held: &'a HashMap<Key, Holding>,
    orders: &'a HashMap<Bucket, Order>,
    method: TaintMethod,
}

fn settle(flow: &TxFlow, ground: &Ground<'_>) -> Settled {
    let mut inflow: HashMap<Key, Inflow> = HashMap::new();
    let mut settled = pass(flow, ground, &inflow);

    for _ in 0..SETTLE_PASSES {
        if settled.inflow == inflow {
            break;
        }
        inflow = std::mem::take(&mut settled.inflow);
        settled = pass(flow, ground, &inflow);
    }

    settled
}

fn pass(flow: &TxFlow, ground: &Ground<'_>, fed: &HashMap<Key, Inflow>) -> Settled {
    let Ground {
        scope,
        transit,
        held,
        orders,
        method,
    } = *ground;
    let mut lasting: HashMap<Key, Holding> = HashMap::new();
    let mut fleeting: HashMap<Key, Holding> = HashMap::new();
    let mut inflow: HashMap<Key, Inflow> = HashMap::new();
    let mut received: HashMap<Key, U256> = HashMap::new();
    let mut tainted = Vec::with_capacity(flow.moves.len());

    for moved in &flow.moves {
        let from_key = (moved.from, moved.asset.clone());
        let taken = if moved.from.is_bridge() {
            if scope.seeds.contains(&moved.from) {
                moved.amount
            } else {
                let paid = orders
                    .get(&moved.from)
                    .map(|order| order.inflow)
                    .unwrap_or_default();
                method.carry(moved.amount, paid.tainted, paid.total)
            }
        } else if transit.contains(&moved.from) {
            method.carry(
                moved.amount,
                passed_through(flow, fed, &moved.from, &moved.asset, Part::Tainted, method),
                passed_through(flow, fed, &moved.from, &moved.asset, Part::Total, method),
            )
        } else if scope.holds(&moved.from) {
            let unseen_tainted = scope.unseen_tainted(&moved.from, &flow.senders);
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
        if moved.to.is_bridge() {
            tainted.push(taken);
            continue;
        }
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
    pool: &Bucket,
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
    use alloy_primitives::{B256, Bytes, TxHash};
    use domain::eth::{
        ContractAction, EthAddress, EthLog, EthReceipt, EthTx, Interaction, InteractionKind,
        MinedTx, PoolInfo, PoolKey, Swap, SwapFamily, TagSource, graph::NativeTransfer,
    };

    use super::*;
    use crate::eth::{
        flows::read,
        logs::{TRANSFER_TOPIC, WITHDRAWAL_TOPIC},
    };

    const SEED: u8 = 0x51;
    const WETH: u8 = 0xee;
    const USDC: u8 = 0xc0;

    fn eth(last_byte: u8) -> EthAddress {
        EthAddress::from([last_byte; 20])
    }

    fn address(last_byte: u8) -> Bucket {
        Bucket::of_eth(1, &eth(last_byte))
    }

    fn usdc() -> Asset {
        Asset::of_eth(1, &eth(USDC))
    }

    fn weth() -> Asset {
        Asset::of_eth(1, &eth(WETH))
    }

    fn tx(block: u64, hash: u8, sender: u8, to: u8, value: u64, data: &'static [u8]) -> EthTx {
        EthTx::builder()
            .tx_hash(TxHash::with_last_byte(hash))
            .block_number(block)
            .timestamp(block * 12)
            .amount(U256::from(value))
            .from(eth(sender))
            .to(eth(to))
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
            meta: Moment {
                tx: TxRef::of_hash(1, &TxHash::with_last_byte(hash)),
                height: block,
                time: block * 12,
            },
            senders: vec![address(sender)],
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
            tracked: Arc::new(tracked.iter().copied().map(address).collect()),
            ..TaintScope::default()
        }
    }

    fn set(bytes: &[u8]) -> HashSet<Bucket> {
        bytes.iter().copied().map(address).collect()
    }

    fn back(
        flows: &[TxFlow],
        targets: HashSet<Bucket>,
        tracked: HashSet<Bucket>,
        sinks: HashSet<Bucket>,
        openings: Openings,
        max_origins: usize,
    ) -> Backtrace {
        trace_back(
            flows,
            &Upstream {
                targets: Arc::new(targets),
                tracked: Arc::new(tracked),
                sinks: Arc::new(sinks),
                openings: Arc::new(openings),
                policy: everything(),
                max_origins,
            },
        )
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
    fn a_logged_coin_transfer_is_counted_once() {
        let system = EthAddress::from(alloy_primitives::address!(
            "0xfffffffffffffffffffffffffffffffffffffffe"
        ));
        let logged = EthLog::new(
            system,
            vec![
                TRANSFER_TOPIC,
                eth(SEED).address().into_word(),
                eth(2).address().into_word(),
            ],
            Bytes::from(U256::from(9).to_be_bytes::<32>().to_vec()),
        );
        let mined = MinedTx::new(
            tx(1, 1, SEED, 2, 9, &[]),
            EthReceipt::new(true, None, vec![logged]),
        );

        let flow = read(1, &mined, &[], None).unwrap();

        assert_eq!(flow.moves.len(), 1);
        assert_eq!(flow.moves[0].asset, Asset::native(1));
    }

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

        let back = back(
            &flows,
            set(&[TARGET]),
            set(&[0x0c]),
            HashSet::new(),
            Openings::new(),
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
        let back = back(
            &flows,
            set(&[TARGET]),
            set(&[0x0c]),
            HashSet::new(),
            Openings::new(),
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

        let back = back(
            &flows,
            set(&[TARGET]),
            HashSet::new(),
            set(&[0x0e]),
            Openings::new(),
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

        let back = back(
            &flows,
            set(&[TARGET]),
            HashSet::new(),
            HashSet::new(),
            Openings::new(),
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
        let reached: HashSet<Bucket> = trace.reached(&scope(&[SEED])).collect();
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
            vec![moved(Asset::of_eth(1, &eth(0x67)), SEED, 0x0b, 1_000_000)],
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
        Arc::make_mut(&mut scope.sinks).insert(address(0x0a));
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

        let hashes: Vec<u8> = flows.iter().map(|flow| flow.meta().tx.id()[31]).collect();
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
        eth(byte).address().into_word()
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
                    eth(USDC),
                    vec![TRANSFER_TOPIC, word(0x0a), word(pair)],
                    3000,
                ),
                log(eth(WETH), vec![TRANSFER_TOPIC, word(pair), word(router)], 1),
                log(eth(WETH), vec![WITHDRAWAL_TOPIC, word(router)], 1),
            ],
        );
        let pool = PoolInfo::new(
            PoolKey::new(eth(pair), None),
            SwapFamily::UniswapV2,
            "uniswap_v2".to_owned(),
            vec![eth(USDC), eth(WETH)],
            Some(3000),
            None,
            TagSource::heuristic("test", 1),
        );
        let swap = Interaction::new(
            receipt.clone(),
            InteractionKind::ContractInteraction {
                contract_address: eth(router),
                interactor: eth(0x0a),
                contract_interaction_type: ContractAction::Swap(Swap::new(
                    pool,
                    eth(USDC),
                    U256::from(3000),
                    eth(WETH),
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
        let swap_flow = read(1, &mined, &interactions, Some(&eth(WETH)))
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
                    ..moved(Asset::native(1), 0x0a, 0x0b, 1)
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
            eth(WETH),
            vec![WITHDRAWAL_TOPIC, eth(router).address().into_word()],
            Bytes::from(U256::from(5).to_be_bytes::<32>().to_vec()),
        );
        let receipt = EthReceipt::new(true, None, vec![withdrawal]);
        let native = |step: NativeTransfer| {
            Interaction::new(receipt.clone(), InteractionKind::NativeTransfer(step))
        };
        let interactions = vec![
            native(NativeTransfer::inner(eth(WETH), eth(router), U256::from(5))),
            native(NativeTransfer::inner(eth(router), eth(0x0b), U256::from(5))),
        ];
        let mined = MinedTx::new(tx(1, 1, SEED, router, 0, &[1, 2, 3, 4]), receipt.clone());

        let flow = read(1, &mined, &interactions, Some(&eth(WETH))).unwrap();
        assert!(!flow.moves.iter().any(|step| step.kind == MoveKind::Payout));
        let natives: Vec<_> = flow
            .moves
            .iter()
            .filter(|step| step.asset == Asset::native(1))
            .map(|step| (step.from, step.to, step.slot))
            .collect();
        assert_eq!(natives.len(), 2);
        assert_eq!(natives[1], (address(router), address(0x0b), 1));
    }

    #[test]
    fn mainnet_knows_its_wrapped_ether() {
        assert!(domain::chain::wrapped_native(1).is_some());
        assert!(domain::chain::wrapped_native(31337).is_none());
    }

    #[test]
    fn a_failed_tx_moves_nothing() {
        let mined = MinedTx::new(
            tx(1, 1, SEED, 0x0b, 5, &[]),
            EthReceipt::new(false, None, Vec::new()),
        );

        assert!(read(1, &mined, &[], None).is_none());
    }

    #[test]
    fn a_plain_value_transfer_keeps_the_first_slot() {
        let mined = MinedTx::new(
            tx(1, 1, SEED, 0x0b, 5, &[]),
            EthReceipt::new(true, None, Vec::new()),
        );

        let flow = read(1, &mined, &[], None).expect("a plain transfer reads");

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
        Arc::make_mut(&mut known.openings).insert((address(0x0a), usdc()), U256::from(900));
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
        let back = back(
            &flows,
            set(&[TARGET]),
            set(&[0x0c]),
            HashSet::new(),
            openings,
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

    fn order_no(byte: u8) -> Bucket {
        Bucket::Bridge(domain::chain::CrossingId {
            protocol: "test_bridge",
            id: [byte; 32],
        })
    }

    fn on(chain: u64, byte: u8) -> Bucket {
        Bucket::of_eth(chain, &eth(byte))
    }

    fn step(from: Bucket, to: Bucket, asset: Asset, amount: u64) -> Move {
        Move {
            slot: 0,
            kind: MoveKind::Transfer,
            asset,
            from,
            to,
            amount: U256::from(amount),
        }
    }

    fn at(chain: u64, time: u64, sender: Bucket, moves: Vec<Move>) -> TxFlow {
        TxFlow {
            meta: Moment {
                tx: TxRef::of_hash(chain, &TxHash::with_last_byte(time as u8)),
                height: if chain == 1 { 9_000 + time } else { time },
                time,
            },
            senders: vec![sender],
            moves,
            conversions: Vec::new(),
        }
    }

    fn crossed() -> Vec<TxFlow> {
        const FAR: u64 = domain::chain::TRON_MAINNET;
        let near = usdc();
        let far = Asset::of_eth(FAR, &eth(USDC));
        let mut flows = vec![
            at(
                1,
                1,
                on(1, 0x0c),
                vec![step(on(1, 0x0c), on(1, 0x0a), near.clone(), 100)],
            ),
            at(
                1,
                2,
                on(1, SEED),
                vec![step(on(1, SEED), on(1, 0x0a), near.clone(), 100)],
            ),
            at(
                1,
                3,
                on(1, 0x0a),
                vec![step(on(1, 0x0a), order_no(1), near, 200)],
            ),
            at(
                FAR,
                4,
                on(FAR, 0x66),
                vec![step(order_no(1), on(FAR, 0x0b), far.clone(), 190)],
            ),
            at(
                FAR,
                5,
                on(FAR, 0x0b),
                vec![step(on(FAR, 0x0b), on(FAR, 0x0d), far, 190)],
            ),
        ];
        flows.reverse();
        order(&mut flows);
        flows
    }

    #[test]
    fn a_bridge_passes_on_the_share_not_the_amount() {
        const FAR: u64 = domain::chain::TRON_MAINNET;
        let scope = TaintScope {
            seeds: HashSet::from([on(1, SEED)]),
            tracked: Arc::new(HashSet::from([on(1, 0x0a), on(FAR, 0x0b)])),
            ..TaintScope::default()
        };
        let traced = trace(&crossed(), &scope, everything());

        let last = traced
            .moves()
            .iter()
            .find(|moved| *moved.to() == on(FAR, 0x0d))
            .unwrap();
        assert_eq!(last.tainted(), U256::from(95));
        assert!(
            traced
                .landed()
                .iter()
                .all(|landing| !landing.address.is_bridge())
        );
        assert!(
            traced
                .moves()
                .iter()
                .all(|moved| *moved.from() != on(FAR, 0x66))
        );
    }

    #[test]
    fn an_order_without_its_other_side_keeps_the_money_in_sight() {
        let mut flows = crossed();
        flows.truncate(3);
        let scope = TaintScope {
            seeds: HashSet::from([on(1, SEED)]),
            tracked: Arc::new(HashSet::from([on(1, 0x0a)])),
            ..TaintScope::default()
        };
        let traced = trace(&flows, &scope, everything());

        let stuck = traced
            .landed()
            .iter()
            .find(|landing| landing.address == order_no(1))
            .unwrap();
        assert_eq!(stuck.tainted, U256::from(100));
        assert_eq!(traced.reached(&scope).count(), 0);
    }

    #[test]
    fn a_source_is_found_across_a_bridge() {
        const FAR: u64 = domain::chain::TRON_MAINNET;
        let found = back(
            &crossed(),
            HashSet::from([on(FAR, 0x0d)]),
            HashSet::from([on(FAR, 0x0b), order_no(1), on(1, 0x0a)]),
            HashSet::new(),
            Openings::new(),
            16,
        );

        let from = |who: Bucket| {
            found
                .origins()
                .iter()
                .find(|origin| *origin.address() == who)
                .map(Origin::amount)
        };
        assert_eq!(from(on(1, SEED)), Some(U256::from(95)));
        assert_eq!(from(on(1, 0x0c)), Some(U256::from(95)));
        assert_eq!(from(order_no(1)), None);
    }

    #[test]
    fn money_from_an_unseen_side_is_named_by_its_order() {
        const FAR: u64 = domain::chain::TRON_MAINNET;
        let mut flows = crossed();
        flows.drain(..3);
        let found = back(
            &flows,
            HashSet::from([on(FAR, 0x0d)]),
            HashSet::from([on(FAR, 0x0b), order_no(1)]),
            HashSet::new(),
            Openings::new(),
            16,
        );

        assert_eq!(found.origins().len(), 1);
        assert_eq!(*found.origins()[0].address(), order_no(1));
        assert_eq!(found.origins()[0].amount(), U256::from(190));
        assert!(found.origins()[0].upstream());
    }

    #[test]
    fn a_bitcoin_spend_joins_inputs_and_keeps_its_change_apart() {
        const BITCOIN: u64 = u64::MAX;
        let coin = |tx: u8, index: u32| Bucket::Output {
            chain: BITCOIN,
            tx: [tx; 32],
            index,
        };
        let btc = Asset::native(BITCOIN);
        let joint = Bucket::Output {
            chain: BITCOIN,
            tx: [3; 32],
            index: u32::MAX,
        };
        let mut spend = at(
            BITCOIN,
            3,
            coin(1, 0),
            vec![
                step(coin(1, 0), joint, btc.clone(), 60),
                step(coin(2, 0), joint, btc.clone(), 40),
                step(joint, coin(3, 0), btc.clone(), 50),
                step(joint, coin(3, 1), btc.clone(), 48),
            ],
        );
        spend.senders.push(coin(2, 0));
        spend.conversions.push(Conversion {
            slot: SYNTHETIC_SLOT,
            pool: joint,
            asset_in: btc.clone(),
            asset_out: btc,
            amount_out: U256::from(100),
        });
        let scope = TaintScope {
            seeds: HashSet::from([coin(1, 0)]),
            ..TaintScope::default()
        };
        let traced = trace(&[spend], &scope, everything());
        let got = |to: Bucket| {
            traced
                .moves()
                .iter()
                .find(|moved| *moved.to() == to)
                .map(TaintedMove::tainted)
        };

        assert_eq!(got(coin(3, 0)), Some(U256::from(30)));
        assert_eq!(got(coin(3, 1)), Some(U256::from(28)));
    }

    #[test]
    fn a_jetton_and_a_token_account_belong_to_their_owner() {
        for (chain, length) in [(u64::MAX - 1, 33), (u64::MAX - 2, 32)] {
            let owner = |byte: u8| {
                Bucket::Account(
                    domain::chain::ChainAddress::new(chain, &vec![byte; length]).unwrap(),
                )
            };
            let asset = Asset {
                chain,
                kind: domain::chain::AssetKind::Token(
                    domain::chain::ChainAddress::new(chain, &vec![9; length]).unwrap(),
                ),
            };
            let flows = vec![
                at(
                    chain,
                    1,
                    owner(1),
                    vec![step(owner(1), owner(2), asset.clone(), 10)],
                ),
                at(chain, 2, owner(2), vec![step(owner(2), owner(3), asset, 4)]),
            ];
            let scope = TaintScope {
                seeds: HashSet::from([owner(1)]),
                tracked: Arc::new(HashSet::from([owner(2)])),
                ..TaintScope::default()
            };
            let traced = trace(&flows, &scope, everything());
            assert_eq!(traced.landed()[0].tainted, U256::from(4));
            assert_eq!(traced.held()[0].2.tainted(), U256::from(6));
        }
    }
}

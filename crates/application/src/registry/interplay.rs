use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use alloy_primitives::{TxHash, U256};

use domain::{
    eth::{ContractAction, EthAddress, InteractionEdge, InteractionKind, TagSource},
    registry::EntityId,
};

pub const FORWARD_WINDOW_SECS: u64 = 86_400;
const HUB_DEGREE: usize = 50;
const MAX_FINDINGS: usize = 500;
const MAX_EVIDENCE: usize = 12;
const MAX_FUNDED: usize = 8;
const MAX_FANOUT: usize = 20;
const RECURRING_MIN: usize = 3;
const MAX_GAS_CLIENTS: usize = 20;
const PEEL_KEEP_PERCENT: u64 = 80;
const PEEL_MIN_HOPS: usize = 3;
const PEEL_MAX_HOPS: usize = 32;
const SPLIT_MIN_HOPS: usize = 3;
const SYNC_WINDOW_SECS: u64 = 60;
const SYNC_MIN_EVENTS: usize = 5;

#[derive(Clone, Debug)]
pub struct Transfer {
    pub tx_hash: TxHash,
    pub timestamp: u64,
    pub from: EthAddress,
    pub to: EthAddress,
    pub asset: String,
    pub amount: U256,
    pub resource: bool,
}

pub const NATIVE_ASSET: &str = "eth";
const DELEGATE: &str = "DelegateResource";

impl Transfer {
    pub fn of_edge(edge: &InteractionEdge) -> Option<Self> {
        if !edge.interaction().receipt().succeeded() {
            return None;
        }
        let (from, to, asset, amount, resource) = match edge.interaction().kind() {
            InteractionKind::NativeTransfer(moved) => (
                *moved.from(),
                *moved.to(),
                NATIVE_ASSET.to_owned(),
                moved.amount(),
                false,
            ),
            InteractionKind::AssetTransfer(moved) => (
                *moved.from(),
                *moved.to(),
                format!("asset:{}", moved.asset().id()),
                moved.amount(),
                false,
            ),
            InteractionKind::ContractInteraction {
                contract_interaction_type:
                    ContractAction::Erc20Transfer {
                        token,
                        from,
                        to,
                        amount,
                    },
                ..
            } => (*from, *to, token.to_string(), *amount, false),
            InteractionKind::SystemAction {
                action,
                from,
                to: Some(to),
                amount,
            } if action.starts_with(DELEGATE) => (*from, *to, "resource".to_owned(), *amount, true),
            _ => return None,
        };
        Some(Self {
            tx_hash: *edge.meta().tx_hash(),
            timestamp: edge.meta().timestamp(),
            from,
            to,
            asset,
            amount,
            resource,
        })
    }
}

#[derive(Clone, Debug)]
pub struct PairFlow {
    pub from: EntityId,
    pub to: EntityId,
    pub asset: String,
    pub amount: U256,
    pub count: usize,
    pub first: u64,
    pub last: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum Signal {
    Forwarder,
    RoundTrip,
    Recurring,
    Layered,
    SharedFunder,
    SharedDeposit,
    SharedGas,
    PeelChain,
    SplitGather,
    Synchronized,
}

impl Signal {
    pub fn as_str(self) -> &'static str {
        match self {
            Signal::Forwarder => "forwarder",
            Signal::RoundTrip => "round_trip",
            Signal::Recurring => "recurring",
            Signal::Layered => "layered",
            Signal::SharedFunder => "shared_funder",
            Signal::SharedDeposit => "shared_deposit",
            Signal::SharedGas => "shared_gas",
            Signal::PeelChain => "peel_chain",
            Signal::SplitGather => "split_gather",
            Signal::Synchronized => "synchronized",
        }
    }

    pub fn directed(self) -> bool {
        matches!(
            self,
            Signal::Forwarder
                | Signal::Recurring
                | Signal::Layered
                | Signal::PeelChain
                | Signal::SplitGather
        )
    }

    pub fn confidence(self) -> f32 {
        match self {
            Signal::Forwarder => 0.7,
            Signal::RoundTrip => 0.6,
            Signal::Recurring => 0.5,
            Signal::Layered => 0.45,
            Signal::SharedFunder => 0.35,
            Signal::SharedDeposit => 0.75,
            Signal::SharedGas => 0.5,
            Signal::PeelChain => 0.55,
            Signal::SplitGather => 0.6,
            Signal::Synchronized => 0.3,
        }
    }

    pub fn source(self) -> TagSource {
        let version = match self {
            Signal::Forwarder | Signal::Layered => 2,
            _ => 1,
        };
        TagSource::heuristic(format!("entity_{}", self.as_str()), version)
    }
}

#[derive(Clone, Debug)]
pub struct Finding {
    pub signal: Signal,
    pub from: EntityId,
    pub to: EntityId,
    pub via: Vec<EthAddress>,
    pub txs: Vec<TxHash>,
    pub count: usize,
    pub first: u64,
    pub last: u64,
    pub detail: String,
}

#[derive(Clone, Debug, Default)]
pub struct Interplay {
    pub pairs: Vec<PairFlow>,
    pub findings: Vec<Finding>,
    pub truncated: bool,
}

#[derive(Default)]
struct Evidence {
    txs: BTreeSet<TxHash>,
    count: usize,
    first: u64,
    last: u64,
}

impl Evidence {
    fn add(&mut self, transfer: &Transfer) {
        if self.count == 0 || transfer.timestamp < self.first {
            self.first = transfer.timestamp;
        }
        self.last = self.last.max(transfer.timestamp);
        self.count += 1;
        if self.txs.len() < MAX_EVIDENCE {
            self.txs.insert(transfer.tx_hash);
        }
    }
}

type Key = (Signal, EntityId, EntityId, Vec<EthAddress>);

fn span_text(seconds: u64) -> String {
    if seconds >= 86_400 {
        format!("{}d", seconds / 86_400)
    } else if seconds >= 3_600 {
        format!("{}h", seconds / 3_600)
    } else if seconds >= 60 {
        format!("{}m", seconds / 60)
    } else {
        format!("{seconds}s")
    }
}

pub fn analyze(
    transfers: &[Transfer],
    owner: &HashMap<EthAddress, EntityId>,
    services: &HashSet<EthAddress>,
) -> Interplay {
    let party = |address: &EthAddress| owner.get(address).copied();
    let mut ordered: Vec<&Transfer> = transfers
        .iter()
        .filter(|transfer| {
            !transfer.resource && transfer.from != transfer.to && !transfer.amount.is_zero()
        })
        .collect();
    ordered.sort_by_key(|transfer| (transfer.timestamp, transfer.tx_hash));

    let mut peers: HashMap<EthAddress, HashSet<EthAddress>> = HashMap::new();
    for transfer in &ordered {
        peers.entry(transfer.from).or_default().insert(transfer.to);
        peers.entry(transfer.to).or_default().insert(transfer.from);
    }
    let middle = |address: &EthAddress| {
        party(address).is_none()
            && *address != EthAddress::ZERO
            && !services.contains(address)
            && peers.get(address).map_or(0, HashSet::len) <= HUB_DEGREE
    };

    let mut pairs: BTreeMap<(EntityId, EntityId, String), PairFlow> = BTreeMap::new();
    let mut direct: BTreeMap<(EntityId, EntityId), Vec<&Transfer>> = BTreeMap::new();
    let mut inbound: HashMap<EthAddress, Vec<(EntityId, &Transfer)>> = HashMap::new();
    let mut outbound: HashMap<EthAddress, Vec<(EntityId, &Transfer)>> = HashMap::new();
    let mut spent: HashMap<EthAddress, Vec<&Transfer>> = HashMap::new();

    for transfer in &ordered {
        let from = party(&transfer.from);
        let to = party(&transfer.to);
        if middle(&transfer.from) {
            spent.entry(transfer.from).or_default().push(transfer);
        }
        match (from, to) {
            (Some(a), Some(b)) if a != b => {
                let flow = pairs
                    .entry((a, b, transfer.asset.clone()))
                    .or_insert_with(|| PairFlow {
                        from: a,
                        to: b,
                        asset: transfer.asset.clone(),
                        amount: U256::ZERO,
                        count: 0,
                        first: transfer.timestamp,
                        last: transfer.timestamp,
                    });
                flow.amount = flow.amount.saturating_add(transfer.amount);
                flow.count += 1;
                flow.first = flow.first.min(transfer.timestamp);
                flow.last = flow.last.max(transfer.timestamp);
                direct.entry((a, b)).or_default().push(transfer);
            }
            (Some(a), None) if middle(&transfer.to) => {
                inbound.entry(transfer.to).or_default().push((a, transfer));
            }
            (None, Some(b)) if middle(&transfer.from) => {
                outbound
                    .entry(transfer.from)
                    .or_default()
                    .push((b, transfer));
            }
            _ => {}
        }
    }

    let mut found: HashMap<Key, (Evidence, String)> = HashMap::new();
    let mut note = |key: Key, transfers: &[&Transfer], detail: String| {
        let slot = found
            .entry(key)
            .or_insert_with(|| (Evidence::default(), detail));
        for transfer in transfers {
            slot.0.add(transfer);
        }
    };

    for ((a, b), there) in &direct {
        if a < b
            && let Some(back) = direct.get(&(*b, *a))
        {
            let both: Vec<&Transfer> = there.iter().chain(back.iter()).copied().collect();
            note(
                (Signal::RoundTrip, *a, *b, Vec::new()),
                &both,
                format!("{} transfers one way and {} back", there.len(), back.len()),
            );
        }
        if there.len() >= RECURRING_MIN {
            let gaps: Vec<u64> = there
                .windows(2)
                .map(|pair| pair[1].timestamp.saturating_sub(pair[0].timestamp))
                .collect();
            let shortest = gaps.iter().copied().min().unwrap_or_default();
            let longest = gaps.iter().copied().max().unwrap_or_default();
            if shortest > 0 && longest.saturating_mul(2) <= shortest.saturating_mul(3) {
                let span = there
                    .last()
                    .map(|last| last.timestamp)
                    .unwrap_or_default()
                    .saturating_sub(there[0].timestamp);
                let every = span / (there.len() as u64 - 1);
                note(
                    (Signal::Recurring, *a, *b, Vec::new()),
                    there,
                    format!("{} transfers about every {}", there.len(), span_text(every)),
                );
            }
        }
    }

    let forwards_to = |hop: &EthAddress, asset: &str| -> Option<EntityId> {
        let outs: Vec<&&Transfer> = spent
            .get(hop)?
            .iter()
            .filter(|out| out.asset == asset)
            .collect();
        let ins: Vec<&Transfer> = inbound
            .get(hop)?
            .iter()
            .map(|(_, came)| *came)
            .filter(|came| came.asset == asset)
            .collect();
        let mut target = None;
        let mut sent = U256::ZERO;
        for out in outs {
            let receiver = party(&out.to)?;
            if target.is_some_and(|known| known != receiver) {
                return None;
            }
            target = Some(receiver);
            sent = sent.saturating_add(out.amount);
            let fed = ins.iter().any(|came| {
                came.timestamp <= out.timestamp
                    && out.timestamp - came.timestamp <= FORWARD_WINDOW_SECS
            });
            if !fed {
                return None;
            }
        }
        let took = ins
            .iter()
            .fold(U256::ZERO, |sum, came| sum.saturating_add(came.amount));
        let kept = took.saturating_sub(sent);
        (kept.saturating_mul(U256::from(100)) <= took)
            .then_some(target)
            .flatten()
    };

    for (hop, ins) in &inbound {
        let Some(outs) = outbound.get(hop) else {
            continue;
        };
        let assets: BTreeSet<&str> = ins.iter().map(|(_, came)| came.asset.as_str()).collect();
        let forwarders: BTreeMap<&str, EntityId> = assets
            .into_iter()
            .filter_map(|asset| Some((asset, forwards_to(hop, asset)?)))
            .collect();
        for (a, came) in ins.iter().take(MAX_FANOUT) {
            for (b, left) in outs
                .iter()
                .filter(|(_, left)| left.asset == came.asset && left.timestamp >= came.timestamp)
                .take(MAX_FANOUT)
            {
                if a == b {
                    continue;
                }
                let (signal, detail) = if forwarders.get(came.asset.as_str()) == Some(b) {
                    (
                        Signal::Forwarder,
                        "an unlabeled address took the funds and sent at least 99% of them on within a day",
                    )
                } else {
                    (
                        Signal::Layered,
                        "the same asset passed through one unlabeled address",
                    )
                };
                note(
                    (signal, *a, *b, vec![*hop]),
                    &[came, left],
                    detail.to_owned(),
                );
            }
        }
    }

    for transfer in &ordered {
        let (first, second) = (transfer.from, transfer.to);
        if !middle(&first) || !middle(&second) {
            continue;
        }
        let (Some(ins), Some(outs)) = (inbound.get(&first), outbound.get(&second)) else {
            continue;
        };
        for (a, came) in ins
            .iter()
            .filter(|(_, came)| {
                came.asset == transfer.asset && came.timestamp <= transfer.timestamp
            })
            .take(MAX_FANOUT)
        {
            for (b, left) in outs
                .iter()
                .filter(|(_, left)| {
                    left.asset == transfer.asset && left.timestamp >= transfer.timestamp
                })
                .take(MAX_FANOUT)
            {
                if a == b {
                    continue;
                }
                note(
                    (Signal::Layered, *a, *b, vec![first, second]),
                    &[came, transfer, left],
                    "funds passed through two unlabeled addresses".to_owned(),
                );
            }
        }
    }

    for (funder, outs) in &spent {
        let mut funded: BTreeMap<EntityId, Vec<&Transfer>> = BTreeMap::new();
        for out in outs {
            if let Some(entity) = party(&out.to) {
                funded.entry(entity).or_default().push(out);
            }
        }
        if funded.len() < 2 || funded.len() > MAX_FUNDED {
            continue;
        }
        let funded: Vec<(EntityId, Vec<&Transfer>)> = funded.into_iter().collect();
        for (index, (a, to_a)) in funded.iter().enumerate() {
            for (b, to_b) in &funded[index + 1..] {
                let both: Vec<&Transfer> = to_a.iter().chain(to_b.iter()).copied().collect();
                note(
                    (Signal::SharedFunder, *a, *b, vec![*funder]),
                    &both,
                    "one unlabeled address sent funds to both".to_owned(),
                );
            }
        }
    }

    shared_deposits(&inbound, &spent, services, &peers, &party, &mut note);
    shared_gas(transfers, services, &party, &mut note);
    split_gather(&inbound, &outbound, &mut note);
    peel_chains(&inbound, &spent, &middle, &party, &mut note);
    synchronized(&ordered, &party, &mut note);

    let mut findings: Vec<Finding> = found
        .into_iter()
        .map(|((signal, from, to, via), (evidence, detail))| Finding {
            signal,
            from,
            to,
            via,
            txs: evidence.txs.into_iter().collect(),
            count: evidence.count,
            first: evidence.first,
            last: evidence.last,
            detail,
        })
        .collect();
    findings.sort_by(|left, right| {
        right
            .signal
            .confidence()
            .total_cmp(&left.signal.confidence())
            .then_with(|| right.count.cmp(&left.count))
            .then_with(|| left.signal.cmp(&right.signal))
            .then_with(|| left.from.cmp(&right.from))
            .then_with(|| left.to.cmp(&right.to))
            .then_with(|| {
                let hex = |via: &[EthAddress]| via.iter().map(EthAddress::hex).collect::<Vec<_>>();
                hex(&left.via).cmp(&hex(&right.via))
            })
    });
    let truncated = findings.len() > MAX_FINDINGS;
    findings.truncate(MAX_FINDINGS);

    let mut pairs: Vec<PairFlow> = pairs.into_values().collect();
    pairs.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then_with(|| left.asset.cmp(&right.asset))
    });

    Interplay {
        pairs,
        findings,
        truncated,
    }
}

type Told<'t> = HashMap<EthAddress, Vec<(EntityId, &'t Transfer)>>;
type Spent<'t> = HashMap<EthAddress, Vec<&'t Transfer>>;

fn sum<'t>(transfers: impl Iterator<Item = &'t Transfer>) -> U256 {
    transfers.fold(U256::ZERO, |sum, transfer| {
        sum.saturating_add(transfer.amount)
    })
}

fn pairs_of<T>(groups: &BTreeMap<EntityId, T>) -> Vec<(EntityId, EntityId, &T, &T)> {
    let list: Vec<(&EntityId, &T)> = groups.iter().collect();
    let mut pairs = Vec::new();
    for (index, (a, left)) in list.iter().enumerate() {
        for (b, right) in &list[index + 1..] {
            pairs.push((**a, **b, *left, *right));
        }
    }
    pairs
}

fn shared_deposits(
    inbound: &Told<'_>,
    spent: &Spent<'_>,
    services: &HashSet<EthAddress>,
    peers: &HashMap<EthAddress, HashSet<EthAddress>>,
    party: &impl Fn(&EthAddress) -> Option<EntityId>,
    note: &mut impl FnMut(Key, &[&Transfer], String),
) {
    for (hop, ins) in inbound {
        let mut payers: BTreeMap<EntityId, Vec<&Transfer>> = BTreeMap::new();
        for (entity, came) in ins {
            payers.entry(*entity).or_default().push(came);
        }
        let Some(outs) = spent.get(hop) else {
            continue;
        };
        if payers.len() < 2 || payers.len() > MAX_FUNDED {
            continue;
        }
        let targets: HashSet<EthAddress> = outs.iter().map(|out| out.to).collect();
        let [target] = targets.into_iter().collect::<Vec<_>>()[..] else {
            continue;
        };
        let served = services.contains(&target)
            || (party(&target).is_none()
                && peers.get(&target).map_or(0, HashSet::len) > HUB_DEGREE);
        if !served {
            continue;
        }
        let asset = &ins[0].1.asset;
        let took = sum(ins
            .iter()
            .map(|(_, came)| *came)
            .filter(|came| came.asset == *asset));
        let sent = sum(outs.iter().copied().filter(|out| out.asset == *asset));
        if took.saturating_sub(sent).saturating_mul(U256::from(10)) > took {
            continue;
        }
        for (a, b, left, right) in pairs_of(&payers) {
            let both: Vec<&Transfer> = left.iter().chain(right.iter()).copied().collect();
            note(
                (Signal::SharedDeposit, a, b, vec![*hop, target]),
                &both,
                "both pay into one address that empties only into a service, like a personal deposit address".to_owned(),
            );
        }
    }
}

fn shared_gas(
    transfers: &[Transfer],
    services: &HashSet<EthAddress>,
    party: &impl Fn(&EthAddress) -> Option<EntityId>,
    note: &mut impl FnMut(Key, &[&Transfer], String),
) {
    let mut lent: HashMap<EthAddress, Vec<&Transfer>> = HashMap::new();
    for transfer in transfers
        .iter()
        .filter(|transfer| transfer.resource && transfer.from != transfer.to)
    {
        lent.entry(transfer.from).or_default().push(transfer);
    }
    for (lender, loans) in lent {
        let clients: HashSet<EthAddress> = loans.iter().map(|loan| loan.to).collect();
        if clients.len() > MAX_GAS_CLIENTS || services.contains(&lender) || party(&lender).is_some()
        {
            continue;
        }
        let mut fed: BTreeMap<EntityId, Vec<&Transfer>> = BTreeMap::new();
        for loan in loans {
            if let Some(entity) = party(&loan.to) {
                fed.entry(entity).or_default().push(loan);
            }
        }
        for (a, b, left, right) in pairs_of(&fed) {
            let both: Vec<&Transfer> = left.iter().chain(right.iter()).copied().collect();
            note(
                (Signal::SharedGas, a, b, vec![lender]),
                &both,
                format!(
                    "one address lends energy or bandwidth to both and to {} addresses in all on this graph",
                    clients.len()
                ),
            );
        }
    }
}

fn split_gather(
    inbound: &Told<'_>,
    outbound: &Told<'_>,
    note: &mut impl FnMut(Key, &[&Transfer], String),
) {
    type Route<'t> = (EthAddress, &'t Transfer, &'t Transfer);
    let mut routes: BTreeMap<(EntityId, EntityId, &str), Vec<Route<'_>>> = BTreeMap::new();
    for (hop, ins) in inbound {
        for (b, left) in outbound.get(hop).into_iter().flatten().take(MAX_FANOUT) {
            let came = ins
                .iter()
                .filter(|(a, came)| {
                    a != b
                        && came.asset == left.asset
                        && came.timestamp <= left.timestamp
                        && left.timestamp - came.timestamp <= FORWARD_WINDOW_SECS
                })
                .max_by_key(|(_, came)| came.timestamp);
            if let Some((a, came)) = came {
                routes
                    .entry((*a, *b, left.asset.as_str()))
                    .or_default()
                    .push((*hop, came, left));
            }
        }
    }
    for ((a, b, _), mut found) in routes {
        found.sort_by_key(|(hop, came, _)| (came.timestamp, hop.hex()));
        let mut start = 0;
        let mut best: &[Route<'_>] = &[];
        let mut best_hops = 0;
        for end in 0..found.len() {
            while found[end].1.timestamp - found[start].1.timestamp > FORWARD_WINDOW_SECS {
                start += 1;
            }
            let hops: HashSet<EthAddress> =
                found[start..=end].iter().map(|(hop, _, _)| *hop).collect();
            if hops.len() > best_hops {
                best_hops = hops.len();
                best = &found[start..=end];
            }
        }
        if best_hops < SPLIT_MIN_HOPS {
            continue;
        }
        let mut via: Vec<EthAddress> = best.iter().map(|(hop, _, _)| *hop).collect();
        via.sort_by_key(EthAddress::hex);
        via.dedup();
        via.truncate(MAX_FANOUT);
        let evidence: Vec<&Transfer> = best
            .iter()
            .flat_map(|(_, came, left)| [*came, *left])
            .collect();
        note(
            (Signal::SplitGather, a, b, via),
            &evidence,
            format!(
                "one asset was split over {best_hops} addresses and gathered again within a day"
            ),
        );
    }
}

fn peel_chains(
    inbound: &Told<'_>,
    spent: &Spent<'_>,
    middle: &impl Fn(&EthAddress) -> bool,
    party: &impl Fn(&EthAddress) -> Option<EntityId>,
    note: &mut impl FnMut(Key, &[&Transfer], String),
) {
    let next = |came: &Transfer| -> Option<(&Transfer, Vec<&Transfer>)> {
        let outs: Vec<&Transfer> = spent
            .get(&came.to)?
            .iter()
            .copied()
            .filter(|out| {
                out.asset == came.asset
                    && out.timestamp >= came.timestamp
                    && out.timestamp - came.timestamp <= FORWARD_WINDOW_SECS
            })
            .collect();
        let main = outs.iter().copied().max_by_key(|out| out.amount)?;
        let floor = came.amount.saturating_mul(U256::from(PEEL_KEEP_PERCENT));
        let carried = main.amount.saturating_mul(U256::from(100));
        if carried < floor || main.amount > came.amount || !middle(&main.to) {
            return None;
        }
        let peeled: Vec<&Transfer> = outs
            .into_iter()
            .filter(|out| out.tx_hash != main.tx_hash || out.to != main.to)
            .collect();
        (!peeled.is_empty()).then_some((main, peeled))
    };

    for ins in inbound.values() {
        for (a, came) in ins.iter().take(MAX_FANOUT) {
            let mut walked = HashSet::from([came.to]);
            let mut chain = vec![came.to];
            let mut evidence = vec![*came];
            let mut paid: BTreeSet<EntityId> = BTreeSet::new();
            let mut current = *came;
            while chain.len() < PEEL_MAX_HOPS {
                let Some((main, peeled)) = next(current) else {
                    break;
                };
                paid.extend(peeled.iter().filter_map(|out| party(&out.to)));
                evidence.push(main);
                evidence.extend(peeled);
                if !walked.insert(main.to) {
                    break;
                }
                chain.push(main.to);
                current = main;
            }
            if chain.len() < PEEL_MIN_HOPS {
                continue;
            }
            paid.remove(a);
            for b in paid {
                note(
                    (Signal::PeelChain, *a, b, chain.clone()),
                    &evidence,
                    format!(
                        "the balance moved over {} fresh addresses, a small part leaving at each step",
                        chain.len()
                    ),
                );
            }
        }
    }
}

fn synchronized(
    ordered: &[&Transfer],
    party: &impl Fn(&EthAddress) -> Option<EntityId>,
    note: &mut impl FnMut(Key, &[&Transfer], String),
) {
    let mut sent: BTreeMap<EntityId, Vec<&Transfer>> = BTreeMap::new();
    for transfer in ordered {
        if let Some(entity) = party(&transfer.from)
            && party(&transfer.to) != Some(entity)
        {
            sent.entry(entity).or_default().push(transfer);
        }
    }
    let (Some(first), Some(last)) = (ordered.first(), ordered.last()) else {
        return;
    };
    let span = last.timestamp.saturating_sub(first.timestamp).max(1);
    for (a, b, left, right) in pairs_of(&sent) {
        let (few, many) = if left.len() <= right.len() {
            (left, right)
        } else {
            (right, left)
        };
        let matched: Vec<&Transfer> = few
            .iter()
            .copied()
            .filter(|one| {
                let at = many.partition_point(|other| {
                    other.timestamp.saturating_add(SYNC_WINDOW_SECS) < one.timestamp
                });
                many.get(at).is_some_and(|other| {
                    other.timestamp <= one.timestamp.saturating_add(SYNC_WINDOW_SECS)
                        && other.tx_hash != one.tx_hash
                })
            })
            .collect();
        let chance = (few.len() as u64)
            .saturating_mul(many.len() as u64)
            .saturating_mul(SYNC_WINDOW_SECS * 2);
        let seen = matched.len() as u64;
        if matched.len() < SYNC_MIN_EVENTS
            || matched.len() * 2 < few.len()
            || seen.saturating_mul(span) < chance.saturating_mul(3)
        {
            continue;
        }
        note(
            (Signal::Synchronized, a, b, Vec::new()),
            &matched,
            format!(
                "{} of {} payments of one side fall within a minute of a payment of the other, at least three times more than by chance",
                matched.len(),
                few.len()
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(byte: u8) -> EthAddress {
        EthAddress::from([byte; 20])
    }

    fn transfer(hash: u8, timestamp: u64, from: u8, to: u8, amount: u64) -> Transfer {
        Transfer {
            tx_hash: TxHash::with_last_byte(hash),
            timestamp,
            from: address(from),
            to: address(to),
            asset: "native".to_owned(),
            amount: U256::from(amount),
            resource: false,
        }
    }

    struct World {
        a: EntityId,
        b: EntityId,
        c: EntityId,
        owner: HashMap<EthAddress, EntityId>,
    }

    fn world() -> World {
        let (a, b, c) = (EntityId::new(), EntityId::new(), EntityId::new());
        let owner = HashMap::from([
            (address(0xa1), a),
            (address(0xa2), a),
            (address(0xb1), b),
            (address(0xc1), c),
        ]);
        World { a, b, c, owner }
    }

    fn signals(found: &Interplay) -> Vec<Signal> {
        found
            .findings
            .iter()
            .map(|finding| finding.signal)
            .collect()
    }

    #[test]
    fn direct_transfers_add_up_per_pair_and_asset() {
        let w = world();
        let found = analyze(
            &[
                transfer(1, 10, 0xa1, 0xb1, 5),
                transfer(2, 20, 0xa2, 0xb1, 7),
                transfer(3, 30, 0xa1, 0xa2, 9),
            ],
            &w.owner,
            &HashSet::new(),
        );

        assert_eq!(found.pairs.len(), 1);
        let pair = &found.pairs[0];
        assert_eq!((pair.from, pair.to), (w.a, w.b));
        assert_eq!(pair.amount, U256::from(12));
        assert_eq!((pair.count, pair.first, pair.last), (2, 10, 20));
    }

    #[test]
    fn money_both_ways_is_a_round_trip() {
        let w = world();
        let found = analyze(
            &[
                transfer(1, 10, 0xa1, 0xb1, 5),
                transfer(2, 20, 0xb1, 0xa2, 5),
            ],
            &w.owner,
            &HashSet::new(),
        );

        assert_eq!(signals(&found), vec![Signal::RoundTrip]);
        assert_eq!(found.findings[0].count, 2);
    }

    #[test]
    fn steady_payments_are_recurring() {
        let w = world();
        let found = analyze(
            &[
                transfer(1, 1_000, 0xa1, 0xc1, 5),
                transfer(2, 2_000, 0xa1, 0xc1, 5),
                transfer(3, 3_100, 0xa1, 0xc1, 5),
            ],
            &w.owner,
            &HashSet::new(),
        );

        assert_eq!(signals(&found), vec![Signal::Recurring]);
        assert_eq!((found.findings[0].from, found.findings[0].to), (w.a, w.c));
        assert!(found.findings[0].detail.contains("every 17m"));
    }

    #[test]
    fn an_address_that_forwards_everything_is_a_forwarder() {
        let w = world();
        let found = analyze(
            &[
                transfer(1, 100, 0xa1, 0x11, 50),
                transfer(2, 200, 0x11, 0xb1, 50),
            ],
            &w.owner,
            &HashSet::new(),
        );

        assert_eq!(signals(&found), vec![Signal::Forwarder]);
        let finding = &found.findings[0];
        assert_eq!((finding.from, finding.to), (w.a, w.b));
        assert_eq!(finding.via, vec![address(0x11)]);
        assert_eq!(finding.txs.len(), 2);
    }

    #[test]
    fn a_partial_or_unrelated_payment_is_not_forwarding() {
        let w = world();
        let partial = analyze(
            &[
                transfer(1, 100, 0xa1, 0x11, 50),
                transfer(2, 200, 0x11, 0xb1, 5),
            ],
            &w.owner,
            &HashSet::new(),
        );
        assert_eq!(signals(&partial), vec![Signal::Layered]);

        let mut dust = transfer(4, 200, 0x11, 0xb1, 50);
        dust.asset = "0xdead".to_owned();
        let unrelated = analyze(
            &[transfer(3, 100, 0xa1, 0x11, 50), dust],
            &w.owner,
            &HashSet::new(),
        );
        assert!(unrelated.findings.is_empty());
    }

    #[test]
    fn a_slow_or_split_hop_is_only_layering() {
        let w = world();
        let found = analyze(
            &[
                transfer(1, 100, 0xa1, 0x11, 50),
                transfer(2, 100 + FORWARD_WINDOW_SECS + 1, 0x11, 0xb1, 50),
                transfer(3, 300, 0xa1, 0x12, 50),
                transfer(4, 400, 0x12, 0xb1, 25),
                transfer(5, 401, 0x12, 0xc1, 25),
            ],
            &w.owner,
            &HashSet::new(),
        );

        let mut got = signals(&found);
        got.sort();
        assert_eq!(
            got,
            vec![
                Signal::Layered,
                Signal::Layered,
                Signal::Layered,
                Signal::SharedFunder
            ]
        );
    }

    #[test]
    fn two_unlabeled_hops_are_followed_in_time_order() {
        let w = world();
        let found = analyze(
            &[
                transfer(1, 100, 0xa1, 0x11, 50),
                transfer(2, 200, 0x11, 0x12, 50),
                transfer(3, 300, 0x12, 0xb1, 50),
                transfer(4, 50, 0x12, 0xc1, 1),
            ],
            &w.owner,
            &HashSet::new(),
        );

        let layered: Vec<&Finding> = found
            .findings
            .iter()
            .filter(|finding| finding.via.len() == 2)
            .collect();
        assert_eq!(layered.len(), 1);
        assert_eq!((layered[0].from, layered[0].to), (w.a, w.b));
        assert_eq!(layered[0].txs.len(), 3);
    }

    #[test]
    fn one_funder_of_two_entities_is_shared() {
        let w = world();
        let found = analyze(
            &[
                transfer(1, 10, 0x55, 0xa1, 1),
                transfer(2, 20, 0x55, 0xc1, 1),
            ],
            &w.owner,
            &HashSet::new(),
        );

        assert_eq!(signals(&found), vec![Signal::SharedFunder]);
        assert_eq!(found.findings[0].via, vec![address(0x55)]);
    }

    #[test]
    fn every_finding_names_its_heuristic() {
        assert_eq!(Signal::Forwarder.source().name(), "entity_forwarder");
        assert!(!Signal::SharedFunder.directed());
    }

    #[test]
    fn one_deposit_address_ties_its_payers() {
        let w = world();
        let transfers = [
            transfer(1, 10, 0xa1, 0x11, 50),
            transfer(2, 20, 0xb1, 0x11, 50),
            transfer(3, 30, 0x11, 0x99, 100),
        ];
        let services = HashSet::from([address(0x99)]);
        let found = analyze(&transfers, &w.owner, &services);
        assert_eq!(signals(&found), vec![Signal::SharedDeposit]);
        assert_eq!(found.findings[0].via, vec![address(0x11), address(0x99)]);
        assert!(
            analyze(&transfers, &w.owner, &HashSet::new())
                .findings
                .is_empty()
        );
    }

    #[test]
    fn a_mass_energy_lender_ties_nobody() {
        let w = world();
        let loan = |hash: u8, to: u8| Transfer {
            resource: true,
            ..transfer(hash, 10, 0x55, to, 1)
        };
        let mut loans = vec![loan(1, 0xa1), loan(2, 0xb1)];
        let found = analyze(&loans, &w.owner, &HashSet::new());
        assert_eq!(signals(&found), vec![Signal::SharedGas]);

        loans.extend((0..MAX_GAS_CLIENTS as u8).map(|client| loan(10 + client, client + 1)));
        assert!(
            analyze(&loans, &w.owner, &HashSet::new())
                .findings
                .is_empty()
        );
    }

    #[test]
    fn a_split_over_three_addresses_is_gathered() {
        let w = world();
        let transfers: Vec<Transfer> = (0..3u8)
            .flat_map(|hop| {
                [
                    transfer(hop * 2 + 1, 100, 0xa1, 0x10 + hop, 50),
                    transfer(hop * 2 + 2, 200, 0x10 + hop, 0xb1, 50),
                ]
            })
            .collect();
        let found = analyze(&transfers, &w.owner, &HashSet::new());
        assert!(signals(&found).contains(&Signal::SplitGather));
        let two = analyze(&transfers[..4], &w.owner, &HashSet::new());
        assert!(!signals(&two).contains(&Signal::SplitGather));
    }

    #[test]
    fn a_balance_peeled_over_fresh_addresses_is_a_chain() {
        let w = world();
        let found = analyze(
            &[
                transfer(1, 100, 0xa1, 0x11, 1_000),
                transfer(2, 200, 0x11, 0x12, 950),
                transfer(3, 210, 0x11, 0xb1, 50),
                transfer(4, 300, 0x12, 0x13, 900),
                transfer(5, 310, 0x12, 0xb1, 50),
            ],
            &w.owner,
            &HashSet::new(),
        );
        let chain: Vec<&Finding> = found
            .findings
            .iter()
            .filter(|finding| finding.signal == Signal::PeelChain)
            .collect();
        assert_eq!(chain.len(), 1);
        assert_eq!((chain[0].from, chain[0].to), (w.a, w.b));
        assert_eq!(
            chain[0].via,
            vec![address(0x11), address(0x12), address(0x13)]
        );
    }

    #[test]
    fn payments_in_step_are_synchronized_but_busy_ones_are_not() {
        let w = world();
        let steady = |gap: u64, count: u8| -> Vec<Transfer> {
            (0..count)
                .flat_map(|step| {
                    let at = 1_000 + u64::from(step) * gap;
                    [
                        transfer(step * 2 + 1, at, 0xa1, 0x31, 1),
                        transfer(step * 2 + 2, at + 20, 0xb1, 0x32, 1),
                    ]
                })
                .collect()
        };
        let slow = analyze(&steady(50_000, 6), &w.owner, &HashSet::new());
        assert!(signals(&slow).contains(&Signal::Synchronized));
        let busy = analyze(&steady(60, 40), &w.owner, &HashSet::new());
        assert!(!signals(&busy).contains(&Signal::Synchronized));
    }
}

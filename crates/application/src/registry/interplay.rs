use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use alloy_primitives::{TxHash, U256};

use domain::{
    eth::{EthAddress, TagSource},
    registry::EntityId,
};

pub const FORWARD_WINDOW_SECS: u64 = 86_400;
const HUB_DEGREE: usize = 50;
const MAX_FINDINGS: usize = 500;
const MAX_EVIDENCE: usize = 12;
const MAX_FUNDED: usize = 8;
const MAX_FANOUT: usize = 20;
const RECURRING_MIN: usize = 3;

#[derive(Clone, Debug)]
pub struct Transfer {
    pub tx_hash: TxHash,
    pub timestamp: u64,
    pub from: EthAddress,
    pub to: EthAddress,
    pub asset: String,
    pub amount: U256,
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
}

impl Signal {
    pub fn as_str(self) -> &'static str {
        match self {
            Signal::Forwarder => "forwarder",
            Signal::RoundTrip => "round_trip",
            Signal::Recurring => "recurring",
            Signal::Layered => "layered",
            Signal::SharedFunder => "shared_funder",
        }
    }

    pub fn directed(self) -> bool {
        matches!(
            self,
            Signal::Forwarder | Signal::Recurring | Signal::Layered
        )
    }

    pub fn confidence(self) -> f32 {
        match self {
            Signal::Forwarder => 0.7,
            Signal::RoundTrip => 0.6,
            Signal::Recurring => 0.5,
            Signal::Layered => 0.45,
            Signal::SharedFunder => 0.35,
        }
    }

    pub fn source(self) -> TagSource {
        TagSource::heuristic(format!("entity_{}", self.as_str()), 1)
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

pub fn analyze(transfers: &[Transfer], owner: &HashMap<EthAddress, EntityId>) -> Interplay {
    let party = |address: &EthAddress| owner.get(address).copied();
    let mut ordered: Vec<&Transfer> = transfers
        .iter()
        .filter(|transfer| transfer.from != transfer.to && !transfer.amount.is_zero())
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

    let forwards_to = |hop: &EthAddress| -> Option<EntityId> {
        let outs = spent.get(hop)?;
        let ins = inbound.get(hop)?;
        let mut target = None;
        for out in outs {
            let receiver = party(&out.to)?;
            if target.is_some_and(|known| known != receiver) {
                return None;
            }
            target = Some(receiver);
            let fed = ins.iter().any(|(_, came)| {
                came.timestamp <= out.timestamp
                    && out.timestamp - came.timestamp <= FORWARD_WINDOW_SECS
            });
            if !fed {
                return None;
            }
        }
        target
    };

    for (hop, ins) in &inbound {
        let Some(outs) = outbound.get(hop) else {
            continue;
        };
        let forwarder = forwards_to(hop);
        for (a, came) in ins.iter().take(MAX_FANOUT) {
            for (b, left) in outs.iter().take(MAX_FANOUT) {
                if a == b || left.timestamp < came.timestamp {
                    continue;
                }
                let signal = if forwarder == Some(*b) {
                    Signal::Forwarder
                } else {
                    Signal::Layered
                };
                let detail = if signal == Signal::Forwarder {
                    "an unlabeled address took the funds and forwarded all of them within a day"
                        .to_owned()
                } else {
                    "funds passed through one unlabeled address".to_owned()
                };
                note((signal, *a, *b, vec![*hop]), &[came, left], detail);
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
            .filter(|(_, came)| came.timestamp <= transfer.timestamp)
            .take(MAX_FANOUT)
        {
            for (b, left) in outs
                .iter()
                .filter(|(_, left)| left.timestamp >= transfer.timestamp)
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
        );

        assert_eq!(signals(&found), vec![Signal::Forwarder]);
        let finding = &found.findings[0];
        assert_eq!((finding.from, finding.to), (w.a, w.b));
        assert_eq!(finding.via, vec![address(0x11)]);
        assert_eq!(finding.txs.len(), 2);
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
        );

        assert_eq!(signals(&found), vec![Signal::SharedFunder]);
        assert_eq!(found.findings[0].via, vec![address(0x55)]);
    }

    #[test]
    fn every_finding_names_its_heuristic() {
        assert_eq!(Signal::Forwarder.source().name(), "entity_forwarder");
        assert!(!Signal::SharedFunder.directed());
    }
}

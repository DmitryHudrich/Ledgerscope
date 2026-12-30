use std::collections::{BTreeMap, HashMap, HashSet};

use alloy_primitives::U256;

use domain::{chain::Bucket, registry::Risk};

use crate::{
    eth::marks::{BucketMarks, UNLABELED, leading},
    taint::{Asset, Backtrace, Direction, FULL_SHARE_BPS, TaintMethod, TaintTrace, share},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Standing {
    Arrived,
    Held,
    Source,
    Opening,
}

impl Standing {
    pub fn as_str(self) -> &'static str {
        match self {
            Standing::Arrived => "arrived",
            Standing::Held => "held",
            Standing::Source => "source",
            Standing::Opening => "opening",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ExposureRow {
    pub address: Bucket,
    pub standing: Standing,
    pub amount: U256,
    pub share_bps: u64,
    pub hops: Option<u32>,
    pub first: Option<u64>,
    pub last: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct CategoryShare {
    pub category: String,
    pub risk: Risk,
    pub amount: U256,
    pub share_bps: u64,
    pub direct: U256,
    pub nearest: Option<u32>,
    pub addresses: usize,
}

#[derive(Clone, Debug)]
pub struct Exposure {
    pub direction: Direction,
    pub method: TaintMethod,
    pub asset: Asset,
    pub total: U256,
    pub unattributed: U256,
    pub rows: Vec<ExposureRow>,
    pub categories: Vec<CategoryShare>,
}

pub fn part_bps(part: U256, whole: U256) -> u64 {
    share(U256::from(FULL_SHARE_BPS), part, whole)
        .try_into()
        .unwrap_or(FULL_SHARE_BPS)
}

struct Draft {
    asset: Asset,
    row: ExposureRow,
}

type Seen = HashMap<Bucket, (u32, u64, u64)>;

fn along(
    trace: &TaintTrace,
    seeds: &HashSet<Bucket>,
    peer: impl Fn(&crate::taint::TaintedMove) -> (Bucket, Bucket),
) -> Seen {
    let mut near: HashMap<Bucket, u32> = seeds.iter().map(|seed| (*seed, 0)).collect();
    let mut times: HashMap<Bucket, (u64, u64)> = HashMap::new();
    let mut hops: Vec<(Bucket, Bucket, bool)> = Vec::new();
    for moved in trace.moves() {
        let (known, next) = peer(moved);
        let at = moved.meta().time;
        let time = times.entry(next).or_insert((at, at));
        time.0 = time.0.min(at);
        time.1 = time.1.max(at);
        hops.push((
            known,
            next,
            trace.transit().contains(&next) || next.is_bridge(),
        ));
    }
    loop {
        let mut changed = false;
        for (known, next, transit) in &hops {
            let Some(depth) = near.get(known).copied() else {
                continue;
            };
            let depth = if *transit {
                depth
            } else {
                depth.saturating_add(1)
            };
            let slot = near.entry(*next).or_insert(u32::MAX);
            if depth < *slot {
                *slot = depth;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    near.into_iter()
        .map(|(address, depth)| {
            let (first, last) = times.get(&address).copied().unwrap_or_default();
            (address, (depth, first, last))
        })
        .collect()
}

pub fn forward(
    trace: &TaintTrace,
    seeds: &HashSet<Bucket>,
    marks: &BucketMarks,
    method: TaintMethod,
) -> Vec<Exposure> {
    let seen = along(trace, seeds, |moved| (*moved.from(), *moved.to()));
    let mut drafts = Vec::new();
    for landing in trace.landed() {
        drafts.push(Draft {
            asset: landing.asset.clone(),
            row: ExposureRow {
                address: landing.address,
                standing: Standing::Arrived,
                amount: landing.tainted,
                share_bps: 0,
                hops: seen.get(&landing.address).map(|(hops, _, _)| *hops),
                first: Some(landing.first),
                last: Some(landing.last),
            },
        });
    }
    for (address, asset, holding) in trace.held() {
        let known = seen.get(address);
        drafts.push(Draft {
            asset: asset.clone(),
            row: ExposureRow {
                address: *address,
                standing: Standing::Held,
                amount: holding.tainted(),
                share_bps: 0,
                hops: known.map(|(hops, _, _)| *hops),
                first: known.map(|(_, first, _)| *first).filter(|at| *at > 0),
                last: known.map(|(_, _, last)| *last).filter(|at| *at > 0),
            },
        });
    }
    settle(Direction::Forward, method, drafts, None, marks)
}

pub fn backward(
    back: &Backtrace,
    targets: &HashSet<Bucket>,
    marks: &BucketMarks,
    method: TaintMethod,
) -> Vec<Exposure> {
    let seen = along(back.trace(), targets, |moved| (*moved.to(), *moved.from()));
    let drafts = back
        .origins()
        .iter()
        .map(|origin| {
            let known = seen.get(origin.address());
            Draft {
                asset: origin.asset().clone(),
                row: ExposureRow {
                    address: *origin.address(),
                    standing: if origin.upstream() {
                        Standing::Source
                    } else {
                        Standing::Opening
                    },
                    amount: origin.amount(),
                    share_bps: 0,
                    hops: known.map(|(hops, _, _)| *hops),
                    first: known.map(|(_, first, _)| *first).filter(|at| *at > 0),
                    last: known.map(|(_, _, last)| *last).filter(|at| *at > 0),
                },
            }
        })
        .collect();
    settle(
        Direction::Backward,
        method,
        drafts,
        Some(back.received()),
        marks,
    )
}

fn settle(
    direction: Direction,
    method: TaintMethod,
    drafts: Vec<Draft>,
    received: Option<&[(Asset, U256)]>,
    marks: &BucketMarks,
) -> Vec<Exposure> {
    let mut grouped: HashMap<Asset, Vec<ExposureRow>> = HashMap::new();
    for (asset, _) in received.into_iter().flatten() {
        grouped.entry(asset.clone()).or_default();
    }
    for draft in drafts {
        if !draft.row.amount.is_zero() {
            grouped.entry(draft.asset).or_default().push(draft.row);
        }
    }

    let mut exposures: Vec<Exposure> = grouped
        .into_iter()
        .map(|(asset, mut rows)| {
            let explained = rows
                .iter()
                .fold(U256::ZERO, |sum, row| sum.saturating_add(row.amount));
            let total = received
                .and_then(|received| received.iter().find(|(known, _)| *known == asset))
                .map_or(explained, |(_, amount)| *amount);
            for row in &mut rows {
                row.share_bps = part_bps(row.amount, total);
            }
            rows.sort_by(|left, right| {
                right
                    .amount
                    .cmp(&left.amount)
                    .then_with(|| left.address.cmp(&right.address))
            });
            Exposure {
                direction,
                method,
                total,
                unattributed: total.saturating_sub(explained),
                categories: by_category(&rows, total, marks),
                rows,
                asset,
            }
        })
        .collect();
    exposures.sort_by(|left, right| left.asset.cmp(&right.asset));
    exposures
}

fn by_category(rows: &[ExposureRow], total: U256, marks: &BucketMarks) -> Vec<CategoryShare> {
    let mut found: BTreeMap<String, (CategoryShare, HashSet<Bucket>)> = BTreeMap::new();
    for row in rows {
        let lead = marks.get(&row.address).and_then(|marks| leading(marks));
        let category = lead.map_or(UNLABELED, |mark| mark.category.as_str());
        let risk = lead.map_or(Risk::None, |mark| mark.risk);
        let (slot, addresses) = found.entry(category.to_owned()).or_insert_with(|| {
            (
                CategoryShare {
                    category: category.to_owned(),
                    risk,
                    amount: U256::ZERO,
                    share_bps: 0,
                    direct: U256::ZERO,
                    nearest: None,
                    addresses: 0,
                },
                HashSet::new(),
            )
        });
        slot.risk = slot.risk.max(risk);
        slot.amount = slot.amount.saturating_add(row.amount);
        if row.hops.is_some_and(|hops| hops <= 1) {
            slot.direct = slot.direct.saturating_add(row.amount);
        }
        slot.nearest = match (slot.nearest, row.hops) {
            (Some(known), Some(hops)) => Some(known.min(hops)),
            (known, hops) => known.or(hops),
        };
        addresses.insert(row.address);
    }
    let mut shares: Vec<CategoryShare> = found
        .into_values()
        .map(|(share, addresses)| CategoryShare {
            share_bps: part_bps(share.amount, total),
            addresses: addresses.len(),
            ..share
        })
        .collect();
    shares.sort_by(|left, right| {
        right
            .amount
            .cmp(&left.amount)
            .then_with(|| left.category.cmp(&right.category))
    });
    shares
}

#[cfg(test)]
mod tests {
    use domain::eth::TagSource;

    use super::*;
    use crate::eth::marks::Mark;

    fn address(byte: u8) -> Bucket {
        Bucket::of_eth(1, &domain::eth::EthAddress::from([byte; 20]))
    }

    fn draft(byte: u8, amount: u64, hops: u32) -> Draft {
        Draft {
            asset: Asset::native(1),
            row: ExposureRow {
                address: address(byte),
                standing: Standing::Source,
                amount: U256::from(amount),
                share_bps: 0,
                hops: Some(hops),
                first: None,
                last: None,
            },
        }
    }

    fn mark(category: &str, risk: Risk) -> Mark {
        Mark {
            category: category.to_owned(),
            name: String::new(),
            risk,
            confidence: 1.0,
            source: TagSource::heuristic("test", 1),
            note: String::new(),
            since: None,
            until: None,
        }
    }

    #[test]
    fn shares_are_of_all_that_came_and_the_rest_stays_visible() {
        let marks = BucketMarks::from([
            (address(1), vec![mark("exchange", Risk::Low)]),
            (address(2), vec![mark("mixer", Risk::High)]),
            (address(3), vec![mark("mixer", Risk::High)]),
        ]);
        let received = [(Asset::native(1), U256::from(1_000))];
        let found = settle(
            Direction::Backward,
            TaintMethod::Haircut,
            vec![
                draft(1, 500, 1),
                draft(2, 100, 3),
                draft(3, 50, 1),
                draft(4, 150, 2),
            ],
            Some(&received),
            &marks,
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].unattributed, U256::from(200));
        let mixer = found[0]
            .categories
            .iter()
            .find(|share| share.category == "mixer")
            .unwrap();
        assert_eq!((mixer.share_bps, mixer.nearest), (1_500, Some(1)));
        assert_eq!((mixer.direct, mixer.addresses), (U256::from(50), 2));
        let unnamed = found[0]
            .categories
            .iter()
            .find(|share| share.category == UNLABELED)
            .unwrap();
        assert_eq!(unnamed.amount, U256::from(150));
    }

    #[test]
    fn an_asset_with_no_known_source_is_wholly_unexplained() {
        let received = [(Asset::native(1), U256::from(9))];
        let found = settle(
            Direction::Backward,
            TaintMethod::Fifo,
            Vec::new(),
            Some(&received),
            &BucketMarks::new(),
        );
        assert_eq!(found[0].unattributed, U256::from(9));
        assert!(found[0].categories.is_empty());
    }
}

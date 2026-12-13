use std::collections::HashMap;

use alloy_primitives::{TxHash, U256};

use crate::eth::EthAddress;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityDirection {
    In,
    Out,
    Within,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActivityToken {
    pub contract: Option<EthAddress>,
    pub symbol: String,
    pub decimals: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActivityEvent {
    pub tx_hash: TxHash,
    pub block: Option<u64>,
    pub timestamp_ms: u64,
    pub direction: ActivityDirection,
    pub counterparty: Option<EthAddress>,
    pub amount: U256,
    pub token: Option<ActivityToken>,
    pub action: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockAnchor {
    pub block: u64,
    pub timestamp_ms: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlacedActivity {
    pub event: ActivityEvent,
    pub block: u64,
    pub exact: bool,
}

pub fn place_activity(
    events: Vec<ActivityEvent>,
    anchors: &[BlockAnchor],
    block_time_ms: u64,
) -> Vec<PlacedActivity> {
    let known: HashMap<TxHash, u64> = events
        .iter()
        .filter_map(|event| Some((event.tx_hash, event.block?)))
        .collect();

    let mut timeline: Vec<BlockAnchor> = anchors
        .iter()
        .copied()
        .chain(events.iter().filter_map(|event| {
            Some(BlockAnchor {
                block: event.block?,
                timestamp_ms: event.timestamp_ms,
            })
        }))
        .collect();
    timeline.sort_by_key(|anchor| (anchor.timestamp_ms, anchor.block));
    timeline.dedup();

    let mut placed: Vec<PlacedActivity> = events
        .into_iter()
        .filter_map(|event| {
            if let Some(block) = event.block.or_else(|| known.get(&event.tx_hash).copied()) {
                return Some(PlacedActivity {
                    event,
                    block,
                    exact: true,
                });
            }
            let block = estimate(&timeline, event.timestamp_ms, block_time_ms)?;
            Some(PlacedActivity {
                event,
                block,
                exact: false,
            })
        })
        .collect();

    placed.sort_by_key(|placed| (placed.block, placed.event.timestamp_ms));
    placed
}

pub fn estimate_block(
    anchors: &[BlockAnchor],
    timestamp_ms: u64,
    block_time_ms: u64,
) -> Option<u64> {
    let mut timeline = anchors.to_vec();
    timeline.sort_by_key(|anchor| (anchor.timestamp_ms, anchor.block));
    estimate(&timeline, timestamp_ms, block_time_ms)
}

fn estimate(timeline: &[BlockAnchor], timestamp_ms: u64, block_time_ms: u64) -> Option<u64> {
    if block_time_ms == 0 {
        return None;
    }
    let after = timeline.partition_point(|anchor| anchor.timestamp_ms < timestamp_ms);
    let nearest = [after.checked_sub(1), Some(after)]
        .into_iter()
        .flatten()
        .filter_map(|index| timeline.get(index))
        .min_by_key(|anchor| anchor.timestamp_ms.abs_diff(timestamp_ms))?;

    let elapsed = i128::from(timestamp_ms) - i128::from(nearest.timestamp_ms);
    let step = i128::from(block_time_ms);
    let blocks = (elapsed + step / 2).div_euclid(step);
    u64::try_from((i128::from(nearest.block) + blocks).max(0)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(byte: u8, block: Option<u64>, timestamp_ms: u64) -> ActivityEvent {
        ActivityEvent {
            tx_hash: TxHash::repeat_byte(byte),
            block,
            timestamp_ms,
            direction: ActivityDirection::In,
            counterparty: None,
            amount: U256::from(1u8),
            token: None,
            action: "Transfer".to_owned(),
        }
    }

    #[test]
    fn a_known_block_stays_exact() {
        let placed = place_activity(vec![event(1, Some(500), 1_000)], &[], 3_000);

        assert_eq!(placed[0].block, 500);
        assert!(placed[0].exact);
    }

    #[test]
    fn the_same_tx_lends_its_block() {
        let placed = place_activity(
            vec![event(1, Some(500), 1_000), event(1, None, 1_000)],
            &[],
            3_000,
        );

        assert!(
            placed
                .iter()
                .all(|placed| placed.block == 500 && placed.exact)
        );
    }

    #[test]
    fn a_timestamp_lands_near_the_closest_anchor() {
        let anchors = [
            BlockAnchor {
                block: 1_000,
                timestamp_ms: 3_000_000,
            },
            BlockAnchor {
                block: 2_000,
                timestamp_ms: 6_000_000,
            },
        ];

        let placed = place_activity(
            vec![event(2, None, 5_700_000), event(3, None, 2_700_000)],
            &anchors,
            3_000,
        );

        assert_eq!(placed[0].block, 900);
        assert_eq!(placed[1].block, 1_900);
        assert!(placed.iter().all(|placed| !placed.exact));
    }

    #[test]
    fn nothing_to_lean_on_drops_the_event() {
        assert!(place_activity(vec![event(2, None, 5_700_000)], &[], 3_000).is_empty());
    }

    #[test]
    fn an_estimate_never_goes_below_genesis() {
        let anchors = [BlockAnchor {
            block: 3,
            timestamp_ms: 30_000,
        }];

        let placed = place_activity(vec![event(2, None, 0)], &anchors, 3_000);

        assert_eq!(placed[0].block, 0);
    }
}

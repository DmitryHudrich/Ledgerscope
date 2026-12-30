use std::{collections::HashSet, str::FromStr, time::Duration};

use alloy_primitives::{TxHash, U256};
use application::eth::ports::{HistoryList, HistorySpan, ScreenerError};
use domain::eth::{ActivityDirection, ActivityEvent, EthAddress};
use serde_json::Value;

const LONGEST_REASON: usize = 200;

pub enum Attempt {
    Done(Result<Value, ScreenerError>),
    Limited(Option<Duration>),
}

pub async fn with_retries<F>(
    waits: &[Duration],
    mut attempt: impl FnMut() -> F,
) -> Result<Value, ScreenerError>
where
    F: Future<Output = Attempt>,
{
    let mut waits = waits.iter();
    loop {
        match attempt().await {
            Attempt::Done(done) => return done,
            Attempt::Limited(hint) => match waits.next() {
                Some(wait) => tokio::time::sleep(hint.unwrap_or(*wait)).await,
                None => return Err(ScreenerError::RateLimited),
            },
        }
    }
}

pub struct Listing {
    pub items: Vec<Value>,
    pub cutoff_ms: Option<u64>,
}

impl Listing {
    pub fn whole(items: Vec<Value>) -> Self {
        Self {
            items,
            cutoff_ms: None,
        }
    }

    pub fn cut(items: Vec<Value>, stamp_ms: impl Fn(&Value) -> Option<u64>) -> Self {
        let cutoff_ms = items.iter().filter_map(stamp_ms).min();
        Self { items, cutoff_ms }
    }
}

pub fn covered(
    events: impl Iterator<Item = ActivityEvent>,
    cutoff_ms: Option<u64>,
) -> Vec<ActivityEvent> {
    events
        .filter(|event| cutoff_ms.is_none_or(|cutoff| event.timestamp_ms >= cutoff))
        .collect()
}

pub fn history_of(
    listings: &[Listing],
    span: HistorySpan,
    hash: impl Fn(&Value) -> Option<TxHash>,
    stamp_ms: impl Fn(&Value) -> Option<u64>,
) -> HistoryList {
    let edges = listings
        .iter()
        .filter(|listing| listing.cutoff_ms.is_some());
    let last = edges.filter_map(|listing| {
        let stamps = listing.items.iter().filter_map(&stamp_ms);
        if span.oldest_first {
            stamps.max()
        } else {
            stamps.min()
        }
    });
    let edge = if span.oldest_first {
        last.min()
    } else {
        last.max()
    };
    let window = span.from_time.saturating_mul(1_000)..=span.to_time.saturating_mul(1_000) + 999;
    let mut found: Vec<(u64, TxHash)> = listings
        .iter()
        .flat_map(|listing| &listing.items)
        .filter_map(|item| Some((stamp_ms(item)?, hash(item)?)))
        .filter(|(stamp, _)| window.contains(stamp))
        .filter(|(stamp, _)| {
            edge.is_none_or(|edge| {
                if span.oldest_first {
                    *stamp <= edge
                } else {
                    *stamp >= edge
                }
            })
        })
        .collect();
    found.sort_unstable();
    if !span.oldest_first {
        found.reverse();
    }
    let mut seen = HashSet::new();
    HistoryList {
        hashes: found
            .into_iter()
            .map(|(_, hash)| hash)
            .filter(|hash| seen.insert(*hash))
            .collect(),
        complete: edge.is_none(),
    }
}

pub fn sides(
    me: &EthAddress,
    from: Option<EthAddress>,
    to: Option<EthAddress>,
) -> (ActivityDirection, Option<EthAddress>) {
    match (from.as_ref() == Some(me), to.as_ref() == Some(me)) {
        (true, true) => (ActivityDirection::Within, from),
        (true, false) => (ActivityDirection::Out, to),
        _ => (ActivityDirection::In, from),
    }
}

pub fn tx_hash(value: &Value) -> Option<TxHash> {
    TxHash::from_str(value.as_str()?).ok()
}

pub fn token_amount(value: &Value) -> U256 {
    value
        .as_str()
        .and_then(|raw| U256::from_str(raw).ok())
        .unwrap_or_default()
}

pub fn refused(reason: &str) -> ScreenerError {
    ScreenerError::Upstream(reason.chars().take(LONGEST_REASON).collect())
}

pub fn unreachable(error: reqwest::Error) -> ScreenerError {
    ScreenerError::Upstream(error.without_url().to_string())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use serde_json::json;

    use super::*;

    const SHORT: [Duration; 2] = [Duration::from_millis(1), Duration::from_millis(1)];

    #[tokio::test]
    async fn a_limited_request_is_repeated_until_the_waits_run_out() {
        let asked = Cell::new(0);
        let answer = with_retries(&SHORT, || {
            asked.set(asked.get() + 1);
            let turn = asked.get();
            async move {
                if turn < 3 {
                    Attempt::Limited(None)
                } else {
                    Attempt::Done(Ok(json!(turn)))
                }
            }
        })
        .await;
        assert_eq!(answer.ok(), Some(json!(3)));

        asked.set(0);
        let refused = with_retries(&SHORT, || {
            asked.set(asked.get() + 1);
            async { Attempt::Limited(Some(Duration::ZERO)) }
        })
        .await;
        assert!(matches!(refused, Err(ScreenerError::RateLimited)));
        assert_eq!(asked.get(), 3);
    }

    #[tokio::test]
    async fn a_failure_is_not_repeated() {
        let asked = Cell::new(0);
        let answer = with_retries(&SHORT, || {
            asked.set(asked.get() + 1);
            async { Attempt::Done(Err(refused("no"))) }
        })
        .await;
        assert!(matches!(answer, Err(ScreenerError::Upstream(_))));
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn the_other_side_depends_on_the_direction() {
        let me = EthAddress::from([1; 20]);
        let other = EthAddress::from([2; 20]);
        assert_eq!(
            sides(&me, Some(me), Some(other)),
            (ActivityDirection::Out, Some(other))
        );
        assert_eq!(
            sides(&me, Some(other), Some(me)),
            (ActivityDirection::In, Some(other))
        );
        assert_eq!(
            sides(&me, Some(me), Some(me)),
            (ActivityDirection::Within, Some(me))
        );
        assert_eq!(sides(&me, Some(me), None), (ActivityDirection::Out, None));
        assert_eq!(sides(&me, None, None), (ActivityDirection::In, None));
    }

    #[test]
    fn a_cut_listing_reaches_back_to_its_oldest_item() {
        let items = vec![json!(30), json!("x"), json!(10)];
        assert_eq!(
            Listing::cut(items.clone(), Value::as_u64).cutoff_ms,
            Some(10)
        );
        assert_eq!(Listing::whole(items).cutoff_ms, None);
    }
}

#[cfg(test)]
mod history_tests {
    use serde_json::json;

    use super::*;

    fn listing(stamps: &[u64], cut: bool) -> Listing {
        Listing {
            items: stamps
                .iter()
                .map(|stamp| json!({ "at": stamp * 1_000, "tx": format!("0x{stamp:064x}") }))
                .collect(),
            cutoff_ms: cut.then_some(0),
        }
    }

    fn times(listings: &[Listing], oldest_first: bool) -> (Vec<u64>, bool) {
        let found = history_of(
            listings,
            HistorySpan {
                from_time: 10,
                to_time: 50,
                oldest_first,
            },
            |item| tx_hash(&item["tx"]),
            |item| item["at"].as_u64(),
        );
        let hashes = found.hashes.iter();
        (
            hashes.map(|hash| u64::from(hash.0[31])).collect(),
            found.complete,
        )
    }

    #[test]
    fn a_history_keeps_only_the_part_both_lists_cover() {
        let lists = [
            listing(&[5, 11, 20, 30], true),
            listing(&[11, 25, 40], false),
        ];
        assert_eq!(times(&lists, true), (vec![11, 20, 25, 30], false));
        let lists = [listing(&[49, 30, 20], true), listing(&[60, 40, 11], false)];
        assert_eq!(times(&lists, false), (vec![49, 40, 30, 20], false));
        let whole = [listing(&[12, 13], false), listing(&[13], false)];
        assert_eq!(times(&whole, true), (vec![12, 13], true));
    }
}

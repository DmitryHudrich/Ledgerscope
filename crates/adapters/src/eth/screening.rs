use std::{str::FromStr, time::Duration};

use alloy_primitives::{TxHash, U256};
use application::eth::ports::ScreenerError;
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

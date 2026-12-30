use std::collections::HashSet;

use alloy_primitives::TxHash;
use domain::eth::{EthAddress, PlacedActivity, place_activity};

use crate::eth::ports::{AddressScreener, ScreenerError};

#[derive(Clone, Debug)]
pub struct ActivityReport {
    pub source: String,
    pub block_time_ms: u64,
    pub events: Vec<PlacedActivity>,
    pub cutoff_ms: Option<u64>,
}

pub async fn screen_activity(
    screener: &dyn AddressScreener,
    address: &EthAddress,
    until_ms: Option<u64>,
    max_events: usize,
) -> Result<ActivityReport, ScreenerError> {
    let screened = screener
        .activity(address, until_ms, max_events.max(1))
        .await?;
    let placed = place_activity(screened.events, &screened.anchors, screener.block_time_ms());

    Ok(ActivityReport {
        source: screener.name().to_owned(),
        block_time_ms: screener.block_time_ms(),
        events: without_token_calls(placed),
        cutoff_ms: screened.cutoff_ms,
    })
}

fn without_token_calls(placed: Vec<PlacedActivity>) -> Vec<PlacedActivity> {
    let moved_tokens: HashSet<TxHash> = placed
        .iter()
        .filter(|placed| placed.event.token.is_some())
        .map(|placed| placed.event.tx_hash)
        .collect();

    placed
        .into_iter()
        .filter(|placed| {
            let event = &placed.event;
            event.token.is_some()
                || !event.amount.is_zero()
                || !moved_tokens.contains(&event.tx_hash)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use alloy_primitives::U256;
    use domain::eth::{ActivityDirection, ActivityEvent, ActivityToken, BlockAnchor};

    use super::*;
    use crate::eth::ports::ScreenedActivity;
    use crate::eth::ports::{HistoryList, HistorySpan};

    struct Fixed(ScreenedActivity);

    #[async_trait::async_trait]
    impl AddressScreener for Fixed {
        fn name(&self) -> &str {
            "fixed"
        }

        fn block_time_ms(&self) -> u64 {
            3_000
        }

        async fn activity(
            &self,
            _address: &EthAddress,
            _until_ms: Option<u64>,
            _max_events: usize,
        ) -> Result<ScreenedActivity, ScreenerError> {
            Ok(self.0.clone())
        }

        async fn history(
            &self,
            _address: &EthAddress,
            _span: HistorySpan,
            _max_txs: usize,
        ) -> Result<HistoryList, ScreenerError> {
            Ok(HistoryList::default())
        }
    }

    fn event(block: Option<u64>, amount: u64, token: bool) -> ActivityEvent {
        ActivityEvent {
            tx_hash: TxHash::repeat_byte(7),
            block,
            timestamp_ms: 9_000,
            direction: ActivityDirection::Out,
            counterparty: None,
            amount: U256::from(amount),
            token: token.then(|| ActivityToken {
                contract: None,
                symbol: "USDT".to_owned(),
                decimals: 6,
            }),
            action: if token {
                "Transfer"
            } else {
                "TriggerSmartContract"
            }
            .to_owned(),
        }
    }

    #[tokio::test]
    async fn a_token_transfer_replaces_its_contract_call() {
        let screener = Fixed(ScreenedActivity {
            events: vec![event(Some(42), 0, false), event(None, 5, true)],
            anchors: vec![BlockAnchor {
                block: 100,
                timestamp_ms: 300_000,
            }],
            cutoff_ms: None,
        });

        let report = screen_activity(&screener, &EthAddress::ZERO, None, 10)
            .await
            .unwrap();

        assert_eq!(report.events.len(), 1);
        assert_eq!(report.events[0].block, 42);
        assert!(report.events[0].exact);
        assert!(report.events[0].event.token.is_some());
    }
}

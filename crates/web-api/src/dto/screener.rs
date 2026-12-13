use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use application::eth::ActivityReport;
use domain::eth::{ActivityDirection, EthAddress, PlacedActivity};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ActivityQuery {
    pub chain: Option<String>,
    pub address: String,
    pub until_ms: Option<u64>,
}

#[derive(Serialize, ToSchema)]
pub struct ActivityResponse {
    chain_id: u64,
    address: String,
    source: String,
    block_time_ms: u64,
    cutoff_ms: Option<u64>,
    events: Vec<ActivityEventResponse>,
}

impl ActivityResponse {
    pub fn new(chain_id: u64, address: &EthAddress, report: ActivityReport) -> Self {
        Self {
            chain_id,
            address: address.to_string(),
            source: report.source,
            block_time_ms: report.block_time_ms,
            cutoff_ms: report.cutoff_ms,
            events: report
                .events
                .into_iter()
                .map(ActivityEventResponse::new)
                .collect(),
        }
    }
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DirectionResponse {
    In,
    Out,
    #[serde(rename = "self")]
    Within,
}

#[derive(Serialize, ToSchema)]
pub struct ActivityTokenResponse {
    address: Option<String>,
    symbol: String,
    decimals: u8,
}

#[derive(Serialize, ToSchema)]
pub struct ActivityEventResponse {
    tx_hash: String,
    block: u64,
    exact: bool,
    timestamp: u64,
    direction: DirectionResponse,
    counterparty: Option<String>,
    #[schema(example = "1500000")]
    amount: String,
    token: Option<ActivityTokenResponse>,
    action: String,
}

impl ActivityEventResponse {
    fn new(placed: PlacedActivity) -> Self {
        let event = placed.event;
        Self {
            tx_hash: event.tx_hash.to_string(),
            block: placed.block,
            exact: placed.exact,
            timestamp: event.timestamp_ms / 1000,
            direction: match event.direction {
                ActivityDirection::In => DirectionResponse::In,
                ActivityDirection::Out => DirectionResponse::Out,
                ActivityDirection::Within => DirectionResponse::Within,
            },
            counterparty: event.counterparty.map(|address| address.to_string()),
            amount: event.amount.to_string(),
            token: event.token.map(|token| ActivityTokenResponse {
                address: token.contract.map(|address| address.to_string()),
                symbol: token.symbol,
                decimals: token.decimals,
            }),
            action: event.action,
        }
    }
}

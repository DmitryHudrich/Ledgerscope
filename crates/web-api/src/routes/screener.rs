use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    routing::get,
};

use application::eth::{ScreenerError, screen_activity};

use crate::{
    dto::{
        parse_address_on,
        screener::{ActivityQuery, ActivityResponse},
    },
    routes::{ApiError, ErrorResponse, chain},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new().route("/screener/activity", get(activity))
}

#[utoipa::path(
    get,
    path = "/screener/activity",
    tag = "screener",
    params(ActivityQuery),
    responses(
        (status = OK, description = "When the address moved funds, by block, newest first from the chain's screener; cutoff_ms says where an unfinished read stopped", body = ActivityResponse),
        (status = BAD_REQUEST, description = "The address is malformed", body = ErrorResponse),
        (status = NOT_FOUND, description = "The chain is not served here or has no screener", body = ErrorResponse),
        (status = TOO_MANY_REQUESTS, description = "The screener is rate limiting", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "The screener did not answer", body = ErrorResponse),
    ),
)]
pub(crate) async fn activity(
    State(state): State<AppState>,
    Query(query): Query<ActivityQuery>,
) -> Result<Json<ActivityResponse>, ApiError> {
    let chain = chain(&state, query.chain.as_deref())?;
    let Some(screener) = chain.screener() else {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            format!("{} has no screener", chain.meta().name),
        ));
    };
    let address = parse_address_on(chain.meta().chain_id, &query.address)
        .map_err(|message| ApiError::new(StatusCode::BAD_REQUEST, message))?;

    let report = screen_activity(
        screener,
        &address,
        query.until_ms,
        state.screener_max_events(),
    )
    .await
    .map_err(|error| match error {
        ScreenerError::RateLimited => ApiError::too_many(error.to_string()),
        ScreenerError::Upstream(_) => {
            tracing::warn!("screener {} failed: {error}", screener.name());
            ApiError::new(StatusCode::BAD_GATEWAY, error.to_string())
        }
    })?;

    Ok(Json(ActivityResponse::new(
        chain.meta().chain_id,
        &address,
        report,
    )))
}

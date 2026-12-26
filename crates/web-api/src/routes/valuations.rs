use axum::{Json, Router, extract::State, routing::get, routing::post};
use time::OffsetDateTime;

use application::eth::{ValuationError, ValueRequest};
use domain::eth::{Currency, Fixed};

use crate::{
    dto::{
        ChainParam,
        valuation::{CurrenciesResponse, ValuationRequest, ValuationResponse},
    },
    routes::{ApiError, ErrorResponse, chain},
    state::AppState,
};

const MAX_ITEMS: usize = 5_000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/valuations", post(value))
        .route("/valuations/currencies", get(currencies))
}

#[utoipa::path(
    get,
    path = "/valuations/currencies",
    tag = "valuations",
    responses((status = OK, description = "The currencies amounts can be valued in and who publishes each rate; enabled is false when the server keeps prices off", body = CurrenciesResponse)),
)]
pub(crate) async fn currencies(State(state): State<AppState>) -> Json<CurrenciesResponse> {
    Json(CurrenciesResponse::new(
        state.valuations().map(|service| service.currencies()),
        MAX_ITEMS,
    ))
}

#[utoipa::path(
    post,
    path = "/valuations",
    tag = "valuations",
    request_body = ValuationRequest,
    responses(
        (status = OK, description = "What each amount was worth at its moment, in the order asked. asset is native, a token address or asset:<trc10 id>; amount is in base units. An amount without a price has value null and a gap, never zero. low_confidence values are left out of totals. An estimate for display: trace funds by token amounts instead", body = ValuationResponse),
        (status = BAD_REQUEST, description = "An unknown currency, a malformed item or too many items", body = ErrorResponse),
        (status = NOT_FOUND, description = "The chain is not served here", body = ErrorResponse),
        (status = SERVICE_UNAVAILABLE, description = "Prices are switched off on this server", body = ErrorResponse),
    ),
)]
pub(crate) async fn value(
    State(state): State<AppState>,
    Json(request): Json<ValuationRequest>,
) -> Result<Json<ValuationResponse>, ApiError> {
    let chain = chain(
        &state,
        request.chain.as_ref().map(ChainParam::selector).as_deref(),
    )?;
    let service = state
        .valuations()
        .ok_or_else(|| ApiError::unavailable("prices are switched off on this server"))?;
    if request.items.len() > MAX_ITEMS {
        return Err(ApiError::bad_request(format!(
            "at most {MAX_ITEMS} items are valued at once"
        )));
    }
    let currency: Currency = request.currency.parse().map_err(ApiError::bad_request)?;
    let custom_rate = request
        .custom_rate
        .as_deref()
        .map(|raw| {
            raw.parse::<Fixed>()
                .ok()
                .filter(|rate| !rate.is_zero())
                .ok_or_else(|| ApiError::bad_request("custom_rate must be a positive number"))
        })
        .transpose()?;
    let meta = chain.meta();
    let items = request
        .items
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            item.into_item(meta.native_decimals)
                .map_err(|message| ApiError::bad_request(format!("item {index}: {message}")))
        })
        .collect::<Result<Vec<_>, _>>()?;

    let appraisal = service
        .value(
            ValueRequest {
                chain_id: meta.chain_id,
                currency,
                custom_rate,
                basis: request.basis.into(),
                now: u64::try_from(OffsetDateTime::now_utc().unix_timestamp()).unwrap_or_default(),
            },
            &items,
        )
        .await
        .map_err(|ValuationError::UnknownCurrency(currency)| {
            ApiError::bad_request(format!(
                "nobody publishes a rate for {currency}, see /valuations/currencies or give custom_rate"
            ))
        })?;

    Ok(Json(ValuationResponse::new(
        meta.chain_id,
        currency,
        &appraisal,
    )))
}

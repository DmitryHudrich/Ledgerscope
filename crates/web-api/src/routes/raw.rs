use std::{str::FromStr, sync::Arc};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};

use adapters::eth::{RawArchive, RawFilter};
use domain::eth::EthAddress;

use domain::chain::ChainFamily as Family;

use crate::{
    auth::{CurrentUser, MaybeUser, accounts},
    dto::raw::{
        BackfillRequest, BackfillResponse, NodeSurveyResponse, RawListRequest, RawMissingRequest,
        RawMissingResponse, RawPageResponse, RawQuery, RawTransactionResponse,
        StoredCoverageResponse,
    },
    routes::{ApiError, ErrorResponse},
    state::{AppState, ChainState},
};

const MAX_BACKFILL_BLOCKS: u64 = 200_000;
const DEFAULT_PAGE: u32 = 100;
const MAX_PAGE: u32 = 500;
const MAX_HASHES: usize = 5_000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/raw/backfill",
            get(backfill_status)
                .post(start_backfill)
                .delete(cancel_backfill),
        )
        .route("/raw/coverage", get(stored_coverage))
        .route("/raw/missing", post(raw_missing))
        .route("/raw/nodes", get(node_data).post(survey_nodes))
        .route("/raw/transactions", post(raw_transactions))
        .route("/raw/transactions/{tx_hash}", get(raw_transaction))
}

fn served<'a>(
    state: &'a AppState,
    selector: Option<&str>,
) -> Result<(&'a ChainState, &'a Arc<RawArchive>), ApiError> {
    let chain = state
        .chain(selector)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "the chain is not served here"))?;
    let archive = chain
        .raw()
        .ok_or_else(|| ApiError::unavailable("raw data needs ClickHouse storage"))?;
    Ok((chain, archive))
}

fn curator(state: &AppState, current: &CurrentUser) -> Result<(), ApiError> {
    if accounts(state)?.registry.gate.is_curator(&current.user) {
        Ok(())
    } else {
        Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "only curators load raw data",
        ))
    }
}

#[utoipa::path(
    get,
    path = "/raw/backfill",
    tag = "graph",
    params(RawQuery),
    responses(
        (status = OK, description = "The raw data backfill of a chain", body = BackfillResponse),
        (status = NOT_FOUND, description = "The chain is not served here", body = ErrorResponse),
    ),
)]
pub(crate) async fn backfill_status(
    State(state): State<AppState>,
    current: CurrentUser,
    Query(query): Query<RawQuery>,
) -> Result<Json<BackfillResponse>, ApiError> {
    curator(&state, &current)?;
    let (chain, archive) = served(&state, query.chain.as_deref())?;
    Ok(Json(BackfillResponse::new(
        chain.meta().chain_id,
        archive.status(),
        archive,
    )))
}

#[utoipa::path(
    post,
    path = "/raw/backfill",
    tag = "graph",
    request_body = BackfillRequest,
    responses(
        (status = OK, description = "Raw transactions, receipts, block headers and optionally traces of the range are being loaded", body = BackfillResponse),
        (status = BAD_REQUEST, description = "A broken or too wide range", body = ErrorResponse),
        (status = FORBIDDEN, description = "Not a curator", body = ErrorResponse),
        (status = CONFLICT, description = "A backfill of this chain is already running", body = ErrorResponse),
    ),
)]
pub(crate) async fn start_backfill(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<BackfillRequest>,
) -> Result<Json<BackfillResponse>, ApiError> {
    curator(&state, &current)?;
    let (chain, archive) = served(&state, request.chain.as_deref())?;
    let listed = !request.blocks.is_empty();
    let fits = if listed {
        request.blocks.len() as u64 <= MAX_BACKFILL_BLOCKS
    } else {
        request.to_block >= request.from_block
            && request.to_block - request.from_block < MAX_BACKFILL_BLOCKS
    };
    if !fits {
        return Err(ApiError::bad_request(format!(
            "the range takes 1 to {MAX_BACKFILL_BLOCKS} blocks"
        )));
    }
    if request.dataset && !archive.has_dataset() {
        return Err(ApiError::bad_request(
            "the aws public dataset does not serve this chain".to_owned(),
        ));
    }
    let started = if listed {
        archive.start_blocks(&request.blocks, request.traces, request.dataset)
    } else {
        archive.start(
            request.from_block,
            request.to_block,
            request.traces,
            request.dataset,
        )
    };
    if !started {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "a backfill of this chain is already running",
        ));
    }
    Ok(Json(BackfillResponse::new(
        chain.meta().chain_id,
        archive.status(),
        archive,
    )))
}

#[utoipa::path(
    delete,
    path = "/raw/backfill",
    tag = "graph",
    params(RawQuery),
    responses(
        (status = NO_CONTENT, description = "The running backfill stops after its current window"),
        (status = FORBIDDEN, description = "Not a curator", body = ErrorResponse),
    ),
)]
pub(crate) async fn cancel_backfill(
    State(state): State<AppState>,
    current: CurrentUser,
    Query(query): Query<RawQuery>,
) -> Result<StatusCode, ApiError> {
    curator(&state, &current)?;
    served(&state, query.chain.as_deref())?.1.cancel();
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/raw/transactions/{tx_hash}",
    tag = "graph",
    params(("tx_hash" = String, Path, description = "Transaction hash"), RawQuery),
    responses(
        (status = OK, description = "The transaction, its receipt, block header and trace exactly as the node sent them; with block given, a missing one is asked from a node", body = RawTransactionResponse),
        (status = NOT_FOUND, description = "No such transaction is stored", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "Clickhouse or the node did not answer", body = ErrorResponse),
    ),
)]
pub(crate) async fn raw_transaction(
    State(state): State<AppState>,
    MaybeUser(user): MaybeUser,
    Path(tx_hash): Path<String>,
    Query(query): Query<RawQuery>,
) -> Result<Json<RawTransactionResponse>, ApiError> {
    let (_, archive) = served(&state, query.chain.as_deref())?;
    let personal = state.personal_rpc(user.as_ref()).await;
    let found = personal
        .scope(archive.transaction(&tx_hash, query.block))
        .await
        .map_err(|error| ApiError::new(StatusCode::BAD_GATEWAY, error.to_string()))?;
    found
        .map(|found| Json(found.into()))
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "the transaction is not stored"))
}

fn party(text: &str) -> Result<String, ApiError> {
    let trimmed = text.trim();
    let hex = trimmed.trim_start_matches("0x");
    if hex.len() == 42 && hex.starts_with("41") {
        return Ok(hex.to_owned());
    }
    let address = EthAddress::from_str(trimmed)
        .map_err(|_| ApiError::bad_request("the address does not parse".to_owned()))?;
    Ok(format!("{:x}", address.address()))
}

#[utoipa::path(
    post,
    path = "/raw/transactions",
    tag = "graph",
    request_body = RawListRequest,
    responses(
        (status = OK, description = "Stored raw transactions, newest first, exactly as the node sent them; address matches the sender or the recipient, hashes narrows to the named transactions", body = RawPageResponse),
        (status = BAD_REQUEST, description = "The address does not parse", body = ErrorResponse),
        (status = SERVICE_UNAVAILABLE, description = "Raw data needs ClickHouse storage", body = ErrorResponse),
    ),
)]
pub(crate) async fn raw_transactions(
    State(state): State<AppState>,
    Json(query): Json<RawListRequest>,
) -> Result<Json<RawPageResponse>, ApiError> {
    if query
        .hashes
        .as_ref()
        .is_some_and(|hashes| hashes.len() > MAX_HASHES)
    {
        return Err(ApiError::bad_request(format!(
            "at most {MAX_HASHES} hashes at once"
        )));
    }
    let (chain, archive) = served(&state, query.chain.as_deref())?;
    let tron = chain.meta().family == Family::Tron;
    let address = query
        .address
        .as_deref()
        .map(str::trim)
        .filter(|address| !address.is_empty())
        .map(party)
        .transpose()?
        .map(|hex| {
            if tron && hex.len() == 40 {
                format!("41{hex}")
            } else {
                hex
            }
        });
    let filter = RawFilter {
        from_block: query.from_block,
        to_block: query.to_block,
        address,
        hashes: query.hashes,
        limit: query.limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE),
        offset: query.offset.unwrap_or_default(),
    };
    let page = archive
        .page(&filter)
        .await
        .map_err(|error| ApiError::new(StatusCode::BAD_GATEWAY, error.to_string()))?;
    Ok(Json(page.into()))
}

#[utoipa::path(
    post,
    path = "/raw/missing",
    tag = "graph",
    request_body = RawMissingRequest,
    responses(
        (status = OK, description = "The given transactions that have no raw data stored", body = RawMissingResponse),
        (status = BAD_REQUEST, description = "Too many hashes", body = ErrorResponse),
        (status = SERVICE_UNAVAILABLE, description = "Raw data needs ClickHouse storage", body = ErrorResponse),
    ),
)]
pub(crate) async fn raw_missing(
    State(state): State<AppState>,
    Json(request): Json<RawMissingRequest>,
) -> Result<Json<RawMissingResponse>, ApiError> {
    if request.hashes.len() > MAX_HASHES {
        return Err(ApiError::bad_request(format!(
            "at most {MAX_HASHES} hashes at once"
        )));
    }
    let (_, archive) = served(&state, request.chain.as_deref())?;
    let missing = archive
        .missing(&request.hashes)
        .await
        .map_err(|error| ApiError::new(StatusCode::BAD_GATEWAY, error.to_string()))?;
    Ok(Json(RawMissingResponse { missing }))
}

async fn surveyed(
    state: &AppState,
    selector: Option<&str>,
) -> Result<NodeSurveyResponse, ApiError> {
    let survey = state
        .chain(selector)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "the chain is not served here"))?
        .survey()
        .ok_or_else(|| ApiError::unavailable("node statistics need ClickHouse storage"))?;
    let nodes = survey
        .nodes()
        .await
        .map_err(|error| ApiError::new(StatusCode::BAD_GATEWAY, error.to_string()))?;
    Ok(NodeSurveyResponse::new(survey.progress(), nodes))
}

#[utoipa::path(
    get,
    path = "/raw/nodes",
    tag = "monitor",
    params(RawQuery),
    responses(
        (status = OK, description = "What every shared rpc node serves (blocks, receipts, logs, archive state, debug and parity traces) and from which block", body = NodeSurveyResponse),
        (status = SERVICE_UNAVAILABLE, description = "Node statistics need ClickHouse storage", body = ErrorResponse),
    ),
)]
pub(crate) async fn node_data(
    State(state): State<AppState>,
    Query(query): Query<RawQuery>,
) -> Result<Json<NodeSurveyResponse>, ApiError> {
    surveyed(&state, query.chain.as_deref()).await.map(Json)
}

#[utoipa::path(
    post,
    path = "/raw/nodes",
    tag = "monitor",
    params(RawQuery),
    responses(
        (status = OK, description = "The shared nodes of the chain are being asked what they serve", body = NodeSurveyResponse),
        (status = FORBIDDEN, description = "Not a curator", body = ErrorResponse),
    ),
)]
pub(crate) async fn survey_nodes(
    State(state): State<AppState>,
    current: CurrentUser,
    Query(query): Query<RawQuery>,
) -> Result<Json<NodeSurveyResponse>, ApiError> {
    curator(&state, &current)?;
    if let Some(survey) = state
        .chain(query.chain.as_deref())
        .and_then(ChainState::survey)
    {
        survey.start();
    }
    surveyed(&state, query.chain.as_deref()).await.map(Json)
}

#[utoipa::path(
    get,
    path = "/raw/coverage",
    tag = "monitor",
    params(RawQuery),
    responses(
        (status = OK, description = "Which block ranges are stored: the graph index, raw data and traces", body = StoredCoverageResponse),
        (status = SERVICE_UNAVAILABLE, description = "Needs ClickHouse storage", body = ErrorResponse),
    ),
)]
pub(crate) async fn stored_coverage(
    State(state): State<AppState>,
    Query(query): Query<RawQuery>,
) -> Result<Json<StoredCoverageResponse>, ApiError> {
    let (chain, archive) = served(&state, query.chain.as_deref())?;
    let ranges = archive
        .coverage()
        .await
        .map_err(|error| ApiError::new(StatusCode::BAD_GATEWAY, error.to_string()))?;
    let head = chain.rpc().head_block().await.ok();
    Ok(Json(StoredCoverageResponse::new(head, ranges)))
}

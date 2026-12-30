use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};

use adapters::eth::{RawArchive, RawFilter};
use application::native::{NativeQuery, NativeTxSource, native_graph};
use domain::{
    eth::{BlockRange, EthAddress},
    native::NativeLimits,
};

use crate::{
    auth::{CurrentUser, MaybeUser, accounts},
    dto::{
        ChainParam,
        native::{LowLevelGraphResponse, LowLevelRequest},
        raw::{
            BackfillRequest, BackfillResponse, NodeSurveyResponse, RawListRequest,
            RawMissingRequest, RawMissingResponse, RawPageResponse, RawQuery,
            RawTransactionResponse, StoredCoverageResponse,
        },
    },
    routes::{ApiError, ErrorResponse, labels::graph_labels},
    state::{AppState, ChainState},
};

const MAX_BACKFILL_BLOCKS: u64 = 200_000;
const DEFAULT_PAGE: u32 = 100;
const MAX_PAGE: u32 = 500;
const MAX_HASHES: usize = 5_000;
const MAX_GRAPH_BLOCKS: u64 = 200_000;
const DEFAULT_GRAPH_TXS: usize = 500;
const MAX_GRAPH_TXS: usize = 5_000;
const DEFAULT_GRAPH_NODES: usize = 2_000;
const MAX_GRAPH_NODES: usize = 10_000;
const MAX_GRAPH_ENTRIES: usize = 100_000;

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
        .route("/graph/low-level", post(low_level_graph))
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
        (status = OK, description = "The transaction, its receipt, block header and trace exactly as the node sent them, and under native the same taken apart: operation, inner calls, logs and what could not be read; with block given, a missing one is asked from a node", body = RawTransactionResponse),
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
        .map(|found| {
            let native = archive.native(&tx_hash, &found);
            Json(RawTransactionResponse::new(found, &native))
        })
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "the transaction is not stored"))
}

fn party(chain: &ChainState, text: Option<&str>) -> Result<Option<EthAddress>, ApiError> {
    text.map(str::trim)
        .filter(|text| !text.is_empty())
        .map(|text| chain.meta().family.parse(text))
        .transpose()
        .map_err(|error| ApiError::bad_request(error.to_string()))
}

fn few_hashes(hashes: Option<&Vec<String>>) -> Result<(), ApiError> {
    if hashes.is_some_and(|hashes| hashes.len() > MAX_HASHES) {
        return Err(ApiError::bad_request(format!(
            "at most {MAX_HASHES} hashes at once"
        )));
    }
    Ok(())
}

fn unanswered(error: std::io::Error) -> ApiError {
    ApiError::new(StatusCode::BAD_GATEWAY, error.to_string())
}

#[utoipa::path(
    post,
    path = "/raw/transactions",
    tag = "graph",
    request_body = RawListRequest,
    responses(
        (status = OK, description = "Stored raw transactions, newest first, exactly as the node sent them; address matches the sender or the recipient, hashes narrows to the named transactions, native adds what each of them did, read apart with the source of every transfer", body = RawPageResponse),
        (status = BAD_REQUEST, description = "The address does not parse", body = ErrorResponse),
        (status = SERVICE_UNAVAILABLE, description = "Raw data needs ClickHouse storage", body = ErrorResponse),
    ),
)]
pub(crate) async fn raw_transactions(
    State(state): State<AppState>,
    Json(query): Json<RawListRequest>,
) -> Result<Json<RawPageResponse>, ApiError> {
    few_hashes(query.hashes.as_ref())?;
    let (chain, archive) = served(&state, query.chain.as_deref())?;
    let address = party(chain, query.address.as_deref())?.map(|address| archive.spelled(&address));
    let filter = RawFilter {
        from_block: query.from_block,
        to_block: query.to_block,
        address,
        hashes: query.hashes,
        limit: query.limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE),
        offset: query.offset.unwrap_or_default(),
    };
    let page = archive.page(&filter).await.map_err(unanswered)?;
    let native = if query.native {
        archive.native_rows(&page.rows).await.map_err(unanswered)?
    } else {
        Vec::new()
    };
    Ok(Json(RawPageResponse::new(page, &native)))
}

#[utoipa::path(
    post,
    path = "/graph/low-level",
    tag = "graph",
    request_body = LowLevelRequest,
    responses(
        (status = OK, description = "The stored raw transactions of the span, newest first, taken apart as the chain recorded them: the operation with its type, inner calls and logs in order, every transfer with the log, inner call or field it was read from, and whatever could not be read under unrecognized with its raw data. address keeps the transactions it sent or received directly. stored_blocks below span.block_count means part of the span has no raw data; truncated says a limit was hit and the older transactions are left out", body = LowLevelGraphResponse),
        (status = BAD_REQUEST, description = "The request is malformed or over the limits", body = ErrorResponse),
        (status = NOT_FOUND, description = "The chain is not served here", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "Clickhouse did not answer", body = ErrorResponse),
        (status = SERVICE_UNAVAILABLE, description = "Raw data needs ClickHouse storage", body = ErrorResponse),
    ),
)]
pub(crate) async fn low_level_graph(
    State(state): State<AppState>,
    MaybeUser(user): MaybeUser,
    Json(request): Json<LowLevelRequest>,
) -> Result<Json<LowLevelGraphResponse>, ApiError> {
    if request.from_block > request.to_block {
        return Err(ApiError::bad_request(
            "from_block must not be above to_block",
        ));
    }
    if request.to_block - request.from_block >= MAX_GRAPH_BLOCKS {
        return Err(ApiError::bad_request(format!(
            "at most {MAX_GRAPH_BLOCKS} blocks in one span"
        )));
    }
    few_hashes(request.hashes.as_ref())?;
    let selector = request.chain.as_ref().map(ChainParam::selector);
    let (chain, archive) = served(&state, selector.as_deref())?;
    let span = BlockRange::new(request.from_block, request.to_block);
    let query = NativeQuery {
        span: Some(span),
        address: party(chain, request.address.as_deref())?,
        hashes: request.hashes,
    };
    let limits = NativeLimits {
        max_transactions: request
            .max_transactions
            .unwrap_or(DEFAULT_GRAPH_TXS)
            .clamp(1, MAX_GRAPH_TXS),
        max_nodes: request
            .max_nodes
            .unwrap_or(DEFAULT_GRAPH_NODES)
            .clamp(1, MAX_GRAPH_NODES),
        max_entries: MAX_GRAPH_ENTRIES,
    };

    let stock = archive.stock(&query).await.map_err(unanswered)?;
    let graph = native_graph(archive.as_ref(), &query, &limits)
        .await
        .map_err(unanswered)?;
    let addresses: Vec<EthAddress> = graph
        .nodes()
        .iter()
        .filter_map(|node| node.bucket.account()?.eth())
        .collect();
    let own = chain
        .labels()
        .fetch_labels_for(&addresses)
        .await
        .map_err(unanswered)?;
    let extra = graph_labels(&state, user.as_ref(), chain.meta().chain_id, addresses).await;
    Ok(Json(LowLevelGraphResponse::new(
        chain.meta(),
        span,
        stock,
        &graph,
        &own,
        &extra,
    )))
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

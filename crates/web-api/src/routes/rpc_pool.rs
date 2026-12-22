use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use std::sync::Arc;

use serde::Deserialize;
use utoipa::IntoParams;

use application::account::{SharedRpcEdit, SharedRpcService};
use domain::account::RpcNodeId;

use crate::{
    auth::{CurrentUser, accounts},
    dto::account::{
        AddSharedRpcNodeRequest, DiscoverRequest, DiscoveredBatchRequest, DiscoveredBatchResponse,
        DiscoveryResponse, SharedRpcNodeResponse, UpdateSharedRpcNodeRequest, parse_id,
    },
    routes::{ApiError, ErrorResponse},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/rpc-pool", get(list).post(add))
        .route(
            "/rpc-pool/discover",
            get(discovery).post(discover).delete(cancel_discovery),
        )
        .route("/rpc-pool/discovered", post(add_discovered))
        .route("/rpc-pool/{node_id}", delete(remove).patch(update))
}

fn admin(state: &AppState, current: &CurrentUser) -> Result<(), ApiError> {
    let accounts = accounts(state)?;
    if accounts.registry.gate.is_curator(&current.user) {
        Ok(())
    } else {
        Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "only curators manage the shared rpc pool",
        ))
    }
}

fn shared(state: &AppState, current: &CurrentUser) -> Result<Arc<SharedRpcService>, ApiError> {
    service(state, current)?;
    accounts(state)?
        .shared_rpc
        .clone()
        .ok_or_else(|| ApiError::unavailable("the shared rpc pool is off on this server"))
}

fn service<'a>(
    state: &'a AppState,
    current: &CurrentUser,
) -> Result<&'a SharedRpcService, ApiError> {
    admin(state, current)?;
    accounts(state)?
        .shared_rpc
        .as_deref()
        .ok_or_else(|| ApiError::unavailable("the shared rpc pool is off on this server"))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PoolQuery {
    chain_id: Option<u64>,
}

#[utoipa::path(
    get,
    path = "/rpc-pool",
    tag = "rpc-pool",
    params(PoolQuery),
    responses(
        (status = OK, description = "The shared nodes kept on the server, keys and header values hidden", body = Vec<SharedRpcNodeResponse>),
        (status = FORBIDDEN, description = "Only curators", body = ErrorResponse),
    ),
)]
pub(crate) async fn list(
    State(state): State<AppState>,
    current: CurrentUser,
    Query(query): Query<PoolQuery>,
) -> Result<Json<Vec<SharedRpcNodeResponse>>, ApiError> {
    let nodes = service(&state, &current)?.list(query.chain_id).await?;
    Ok(Json(
        nodes.iter().map(SharedRpcNodeResponse::from).collect(),
    ))
}

#[utoipa::path(
    post,
    path = "/rpc-pool",
    tag = "rpc-pool",
    request_body = AddSharedRpcNodeRequest,
    responses(
        (status = CREATED, description = "The node answered as the chain and joined the shared pool", body = SharedRpcNodeResponse),
        (status = BAD_REQUEST, description = "The URL or a header is not allowed or the node did not pass the check", body = ErrorResponse),
        (status = CONFLICT, description = "The pool already has this node", body = ErrorResponse),
        (status = FORBIDDEN, description = "Only curators", body = ErrorResponse),
    ),
)]
pub(crate) async fn add(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<AddSharedRpcNodeRequest>,
) -> Result<(StatusCode, Json<SharedRpcNodeResponse>), ApiError> {
    let headers = request
        .headers
        .into_iter()
        .map(|header| header.into_header().map_err(ApiError::bad_request))
        .collect::<Result<Vec<_>, _>>()?;
    let node = service(&state, &current)?
        .add(request.chain_id, &request.url, headers)
        .await?;
    Ok((StatusCode::CREATED, Json((&node).into())))
}

#[utoipa::path(
    patch,
    path = "/rpc-pool/{node_id}",
    tag = "rpc-pool",
    params(("node_id" = String, Path, description = "Shared rpc node id")),
    request_body = UpdateSharedRpcNodeRequest,
    responses(
        (status = OK, description = "Saved and applied to the pool", body = SharedRpcNodeResponse),
        (status = BAD_REQUEST, description = "Not allowed or the node did not pass the check", body = ErrorResponse),
        (status = NOT_FOUND, description = "No such node", body = ErrorResponse),
        (status = FORBIDDEN, description = "Only curators", body = ErrorResponse),
    ),
)]
pub(crate) async fn update(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
    Json(request): Json<UpdateSharedRpcNodeRequest>,
) -> Result<Json<SharedRpcNodeResponse>, ApiError> {
    let id: RpcNodeId = parse_id(&raw, "rpc node")?;
    let node = service(&state, &current)?
        .update(
            id,
            SharedRpcEdit {
                url: request.url,
                headers: request.headers.map(|headers| {
                    headers
                        .into_iter()
                        .map(|header| header.into_edit())
                        .collect()
                }),
                enabled: request.enabled,
            },
        )
        .await?;
    Ok(Json((&node).into()))
}

#[utoipa::path(
    delete,
    path = "/rpc-pool/{node_id}",
    tag = "rpc-pool",
    params(("node_id" = String, Path, description = "Shared rpc node id")),
    responses(
        (status = NO_CONTENT, description = "The node left the pool"),
        (status = NOT_FOUND, description = "No such node", body = ErrorResponse),
        (status = FORBIDDEN, description = "Only curators", body = ErrorResponse),
    ),
)]
pub(crate) async fn remove(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id: RpcNodeId = parse_id(&raw, "rpc node")?;
    service(&state, &current)?.delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/rpc-pool/discover",
    tag = "rpc-pool",
    request_body = DiscoverRequest,
    responses(
        (status = ACCEPTED, description = "Probing the public nodes of the chain started in the background, or the one already running is returned", body = DiscoveryResponse),
        (status = FORBIDDEN, description = "Only curators", body = ErrorResponse),
    ),
)]
pub(crate) async fn discover(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<DiscoverRequest>,
) -> Result<(StatusCode, Json<DiscoveryResponse>), ApiError> {
    let shared = shared(&state, &current)?;
    let job = shared
        .start_discovery(request.chain_id, request.refresh)
        .await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(DiscoveryResponse::new(request.chain_id, job)),
    ))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DiscoveryQuery {
    chain_id: u64,
}

#[utoipa::path(
    get,
    path = "/rpc-pool/discover",
    tag = "rpc-pool",
    params(DiscoveryQuery),
    responses(
        (status = OK, description = "The last probe of the chain's public nodes: progress and the nodes that answered so far, fastest first; null when none was started since the server came up", body = Option<DiscoveryResponse>),
        (status = FORBIDDEN, description = "Only curators", body = ErrorResponse),
    ),
)]
pub(crate) async fn discovery(
    State(state): State<AppState>,
    current: CurrentUser,
    Query(query): Query<DiscoveryQuery>,
) -> Result<Json<Option<DiscoveryResponse>>, ApiError> {
    let job = service(&state, &current)?.discovery(query.chain_id).await?;
    Ok(Json(
        job.map(|job| DiscoveryResponse::new(query.chain_id, job)),
    ))
}

#[utoipa::path(
    post,
    path = "/rpc-pool/discovered",
    tag = "rpc-pool",
    request_body = DiscoveredBatchRequest,
    responses(
        (status = OK, description = "The chosen nodes that passed the check joined the pool", body = DiscoveredBatchResponse),
        (status = FORBIDDEN, description = "Only curators", body = ErrorResponse),
    ),
)]
pub(crate) async fn add_discovered(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<DiscoveredBatchRequest>,
) -> Result<Json<DiscoveredBatchResponse>, ApiError> {
    let (added, failed) = service(&state, &current)?
        .add_discovered(request.chain_id, request.urls)
        .await?;
    Ok(Json(DiscoveredBatchResponse::new(&added, failed)))
}

#[utoipa::path(
    delete,
    path = "/rpc-pool/discover",
    tag = "rpc-nodes",
    params(PoolQuery),
    responses(
        (status = NO_CONTENT, description = "The running search for public nodes of the chain is stopped"),
        (status = BAD_REQUEST, description = "No chain_id", body = ErrorResponse),
        (status = FORBIDDEN, description = "Only curators manage the shared pool", body = ErrorResponse),
    ),
)]
pub(crate) async fn cancel_discovery(
    State(state): State<AppState>,
    current: CurrentUser,
    Query(query): Query<PoolQuery>,
) -> Result<StatusCode, ApiError> {
    let chain_id = query
        .chain_id
        .ok_or_else(|| ApiError::bad_request("chain_id is required"))?;
    shared(&state, &current)?.cancel_discovery(chain_id);
    Ok(StatusCode::NO_CONTENT)
}

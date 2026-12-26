use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, post},
};

use application::{
    eth::Exploration,
    registry::{Suggestion, interplay::Transfer},
};
use domain::registry::{DismissalId, EntityId};

use crate::{
    auth::{CurrentUser, accounts},
    dto::{
        GraphRequest, RpcConfirmationResponse, ScopeRequest,
        account::parse_id,
        graph_entities::{
            DismissRequest, DismissalResponse, GraphEntitiesRequest, GraphEntitiesResponse,
            InterplayRequest, InterplayResponse, InterplayScanResponse,
        },
    },
    risk,
    routes::{
        ApiError, ErrorResponse, chain, ensure_mined, explore_request, registry::parse_addresses,
    },
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/graph/entities", post(graph_entities))
        .route("/graph/entities/interplay", post(interplay))
        .route("/graph/entities/interplay/scan", post(scan))
        .route("/graph/entities/dismissals", post(dismiss))
        .route("/graph/entities/dismissals/{dismissal_id}", delete(restore))
}

#[utoipa::path(
    post,
    path = "/graph/entities",
    tag = "registry",
    request_body = GraphEntitiesRequest,
    responses(
        (status = OK, description = "The entities behind the given graph addresses with their members, facts and relations, and the links between them by shared field values and registry relations", body = GraphEntitiesResponse),
        (status = BAD_REQUEST, description = "More than 10000 addresses or a broken address", body = ErrorResponse),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
    ),
)]
pub(crate) async fn graph_entities(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<GraphEntitiesRequest>,
) -> Result<Json<GraphEntitiesResponse>, ApiError> {
    let chain_id = request.chain.resolve(&state)?;
    let addresses = parse_addresses(&request.addresses)?;
    let overlay = accounts(&state)?
        .registry
        .graph
        .overlay(&current.actor, chain_id, &addresses)
        .await?;
    Ok(Json(GraphEntitiesResponse::new(chain_id, &overlay)))
}

#[utoipa::path(
    post,
    path = "/graph/entities/interplay",
    tag = "registry",
    request_body = InterplayRequest,
    responses(
        (status = OK, description = "Transfers between entities summed per pair and asset, and heuristic findings on how they interact through unlabeled addresses", body = InterplayResponse),
        (status = BAD_REQUEST, description = "More than 50000 transfers or a broken field", body = ErrorResponse),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
    ),
)]
pub(crate) async fn interplay(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<InterplayRequest>,
) -> Result<Json<InterplayResponse>, ApiError> {
    let chain_id = request.chain.resolve(&state)?;
    let transfers = request
        .transfers
        .iter()
        .map(|transfer| transfer.parse())
        .collect::<Result<Vec<_>, _>>()?;
    let report = accounts(&state)?
        .registry
        .graph
        .interplay(
            &current.actor,
            chain_id,
            &transfers,
            &risk::markers(&state, chain_id, Some(&current.actor)).await?,
        )
        .await?;
    Ok(Json(InterplayResponse::new(chain_id, &report)))
}

#[utoipa::path(
    post,
    path = "/graph/entities/interplay/scan",
    tag = "registry",
    request_body = GraphRequest,
    responses(
        (status = OK, description = "The same analysis over every transfer the index holds around the roots in the span, not only over what a canvas shows. Give the addresses of the entities as roots", body = InterplayScanResponse),
        (status = CONFLICT, description = "Part of the span is not indexed, resend with confirm_rpc", body = RpcConfirmationResponse),
        (status = BAD_REQUEST, description = "The request is malformed or over the limits", body = ErrorResponse),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
        (status = NOT_FOUND, description = "The chain is not served here", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "Clickhouse or the node did not answer", body = ErrorResponse),
    ),
)]
pub(crate) async fn scan(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<GraphRequest>,
) -> Result<Response, ApiError> {
    let personal = state.personal_rpc(Some(&current.user)).await;
    personal.scope(scan_graph(&state, &current, request)).await
}

async fn scan_graph(
    state: &AppState,
    current: &CurrentUser,
    request: GraphRequest,
) -> Result<Response, ApiError> {
    if let ScopeRequest::Blocks = request.scope {
        return Err(ApiError::bad_request(
            "the scan starts from entity addresses, not from a block sweep",
        ));
    }
    let chain = chain(
        state,
        request
            .chain
            .as_ref()
            .map(|chain| chain.selector())
            .as_deref(),
    )?;
    let asked = explore_request(&request)?;
    ensure_mined(chain, &request).await?;
    let span = asked.span();
    let graph = match chain.explorer().explore(asked).await? {
        Exploration::Graph(graph) => graph,
        Exploration::RpcNeeded(plan) => {
            return Ok((
                StatusCode::CONFLICT,
                Json(RpcConfirmationResponse::new(&plan, span)),
            )
                .into_response());
        }
    };
    let transfers: Vec<Transfer> = graph.edges().iter().filter_map(Transfer::of_edge).collect();
    let chain_id = chain.meta().chain_id;
    let report = accounts(state)?
        .registry
        .graph
        .interplay(
            &current.actor,
            chain_id,
            &transfers,
            &risk::markers(state, chain_id, Some(&current.actor)).await?,
        )
        .await?;
    Ok(Json(InterplayScanResponse::new(
        chain.meta(),
        &report,
        &graph,
        transfers.len(),
    ))
    .into_response())
}

#[utoipa::path(
    post,
    path = "/graph/entities/dismissals",
    tag = "registry",
    request_body = DismissRequest,
    responses(
        (status = OK, description = "The suggested link is dismissed for you and stops being suggested", body = DismissalResponse),
        (status = BAD_REQUEST, description = "Not two different entities or an empty basis", body = ErrorResponse),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
    ),
)]
pub(crate) async fn dismiss(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<DismissRequest>,
) -> Result<Json<DismissalResponse>, ApiError> {
    let low: EntityId = parse_id(&request.from, "entity")?;
    let high: EntityId = parse_id(&request.to, "entity")?;
    let dismissal = accounts(&state)?
        .registry
        .graph
        .dismiss(
            &current.actor,
            Suggestion {
                low,
                high,
                basis: request.basis,
                label: request.label,
                value: request.value,
            },
        )
        .await?;
    Ok(Json(DismissalResponse::from(&dismissal)))
}

#[utoipa::path(
    delete,
    path = "/graph/entities/dismissals/{dismissal_id}",
    tag = "registry",
    params(("dismissal_id" = String, Path, description = "The dismissal to take back")),
    responses(
        (status = NO_CONTENT, description = "The link is suggested again"),
        (status = NOT_FOUND, description = "No such dismissal of yours", body = ErrorResponse),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
    ),
)]
pub(crate) async fn restore(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id: DismissalId = parse_id(&raw, "dismissal")?;
    accounts(&state)?
        .registry
        .graph
        .restore(&current.actor, id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

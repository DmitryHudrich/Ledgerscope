use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};

use application::registry::{NewAttribution, NewCluster, TargetInput};
use domain::{
    eth::EthAddress,
    registry::{AttributionId, ClusterId, EntityId, OperationId},
};

use crate::{
    auth::{CurrentUser, accounts},
    dto::{
        account::{UserLabelResponse, parse_id},
        parse_address,
        registry::{
            AddMembersRequest, AddressResponse, AtQuery, AttributionResponse,
            ClusterChangeResponse, ClusterResponse, CreateAttributionRequest, CreateClusterRequest,
            CreatedAttributionResponse, LookupRequest, MemberPage, MergeRequest, OperationPage,
            OperationResponse, PageQuery, ReasonQuery, ReasonRequest, SplitRequest, TargetDto,
            parse_time, resolve_chain,
        },
    },
    routes::{ApiError, ErrorResponse},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/addresses/lookup", post(lookup))
        .route("/addresses/{chain}/{address}", get(address))
        .route("/clusters", post(create_cluster))
        .route("/clusters/merge", post(merge))
        .route("/clusters/operations/{op_id}/revert", post(revert))
        .route("/clusters/{cluster_id}", get(cluster))
        .route(
            "/clusters/{cluster_id}/addresses",
            get(members).post(add_members),
        )
        .route("/clusters/{cluster_id}/history", get(history))
        .route("/clusters/{cluster_id}/split", post(split))
        .route("/attributions", post(create_attribution))
        .route(
            "/attributions/{attribution_id}",
            get(attribution).delete(retire_attribution),
        )
}

fn bad(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, message)
}

pub(crate) fn parse_addresses(raw: &[String]) -> Result<Vec<EthAddress>, ApiError> {
    raw.iter()
        .map(|address| parse_address(address).map_err(bad))
        .collect()
}

fn change(
    (cluster, op): (
        application::registry::Cluster,
        application::registry::Operation,
    ),
) -> ClusterChangeResponse {
    ClusterChangeResponse {
        cluster: (&cluster).into(),
        operation: (&op).into(),
    }
}

#[utoipa::path(
    get,
    path = "/addresses/{chain}/{address}",
    tag = "registry",
    params(
        ("chain" = String, Path, description = "Chain id or slug"),
        ("address" = String, Path, description = "0x or tron base58 address"),
        AtQuery,
    ),
    responses(
        (status = OK, description = "Address, cluster, entity, categories and risk in one go", body = AddressResponse),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
    ),
)]
pub(crate) async fn address(
    State(state): State<AppState>,
    current: CurrentUser,
    Path((chain, raw)): Path<(String, String)>,
    Query(query): Query<AtQuery>,
) -> Result<Json<AddressResponse>, ApiError> {
    let chain_id = resolve_chain(&state, &chain)?;
    let address = parse_address(&raw).map_err(bad)?;
    let at = parse_time(query.at.as_deref(), "at")?;
    let accounts = accounts(&state)?;
    let resolved = accounts
        .registry
        .attributions
        .resolve(&current.actor, &[(chain_id, address)], at)
        .await?;
    let labels = accounts
        .labels
        .visible(&current.user, Some(chain_id), Some(&[address]))
        .await?;
    let resolved = resolved.first().ok_or_else(|| {
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "lookup came back empty")
    })?;
    Ok(Json(AddressResponse::new(
        resolved,
        labels.iter().map(UserLabelResponse::from).collect(),
    )))
}

#[utoipa::path(
    post,
    path = "/addresses/lookup",
    tag = "registry",
    request_body = LookupRequest,
    responses(
        (status = OK, description = "One answer per item in the same order, unknown addresses come back with cluster null", body = Vec<AddressResponse>),
        (status = BAD_REQUEST, description = "More than 1000 items or a broken address", body = ErrorResponse),
    ),
)]
pub(crate) async fn lookup(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<LookupRequest>,
) -> Result<Json<Vec<AddressResponse>>, ApiError> {
    let at = parse_time(request.at.as_deref(), "at")?;
    let items = request
        .items
        .iter()
        .map(|item| {
            Ok((
                item.chain.resolve(&state)?,
                parse_address(&item.address).map_err(bad)?,
            ))
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    let resolved = accounts(&state)?
        .registry
        .attributions
        .resolve(&current.actor, &items, at)
        .await?;
    Ok(Json(
        resolved
            .iter()
            .map(|resolved| AddressResponse::new(resolved, Vec::new()))
            .collect(),
    ))
}

#[utoipa::path(
    post,
    path = "/clusters",
    tag = "registry",
    request_body = CreateClusterRequest,
    responses(
        (status = CREATED, description = "The new cluster and the operation that made it", body = ClusterChangeResponse),
        (status = CONFLICT, description = "Some addresses already sit in a cluster of this scope", body = ErrorResponse),
    ),
)]
pub(crate) async fn create_cluster(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<CreateClusterRequest>,
) -> Result<(StatusCode, Json<ClusterChangeResponse>), ApiError> {
    let new = NewCluster {
        scope: request.scope.input()?,
        chain_id: request.chain.resolve(&state)?,
        addresses: parse_addresses(&request.addresses)?,
        heuristic: request.heuristic,
        reason: request.reason,
    };
    let made = accounts(&state)?
        .registry
        .clusters
        .create(&current.actor, new)
        .await?;
    Ok((StatusCode::CREATED, Json(change(made))))
}

#[utoipa::path(
    get,
    path = "/clusters/{cluster_id}",
    tag = "registry",
    params(("cluster_id" = String, Path, description = "Cluster id")),
    responses(
        (status = OK, description = "The cluster", body = ClusterResponse),
        (status = NOT_FOUND, description = "No such cluster among visible ones", body = ErrorResponse),
    ),
)]
pub(crate) async fn cluster(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
) -> Result<Json<ClusterResponse>, ApiError> {
    let id: ClusterId = parse_id(&raw, "cluster")?;
    let cluster = accounts(&state)?
        .registry
        .clusters
        .get(&current.actor, id)
        .await?;
    Ok(Json((&cluster).into()))
}

#[utoipa::path(
    get,
    path = "/clusters/{cluster_id}/addresses",
    tag = "registry",
    params(("cluster_id" = String, Path, description = "Cluster id"), PageQuery),
    responses((status = OK, description = "Current members of the cluster", body = MemberPage)),
)]
pub(crate) async fn members(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
    Query(page): Query<PageQuery>,
) -> Result<Json<MemberPage>, ApiError> {
    let id: ClusterId = parse_id(&raw, "cluster")?;
    let paged = accounts(&state)?
        .registry
        .clusters
        .members(&current.actor, id, page.page()?)
        .await?;
    Ok(Json(MemberPage::new(&paged)))
}

#[utoipa::path(
    post,
    path = "/clusters/{cluster_id}/addresses",
    tag = "registry",
    params(("cluster_id" = String, Path, description = "Cluster id")),
    request_body = AddMembersRequest,
    responses(
        (status = OK, description = "The grown cluster", body = ClusterChangeResponse),
        (status = CONFLICT, description = "Some addresses already sit in a cluster of this scope", body = ErrorResponse),
    ),
)]
pub(crate) async fn add_members(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
    Json(request): Json<AddMembersRequest>,
) -> Result<Json<ClusterChangeResponse>, ApiError> {
    let id: ClusterId = parse_id(&raw, "cluster")?;
    let made = accounts(&state)?
        .registry
        .clusters
        .add(
            &current.actor,
            id,
            parse_addresses(&request.addresses)?,
            request.heuristic,
            &request.reason,
        )
        .await?;
    Ok(Json(change(made)))
}

#[utoipa::path(
    get,
    path = "/clusters/{cluster_id}/history",
    tag = "registry",
    params(("cluster_id" = String, Path, description = "Cluster id"), PageQuery),
    responses((status = OK, description = "Merges, splits, attributions and reverts, newest first", body = OperationPage)),
)]
pub(crate) async fn history(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
    Query(page): Query<PageQuery>,
) -> Result<Json<OperationPage>, ApiError> {
    let id: ClusterId = parse_id(&raw, "cluster")?;
    let paged = accounts(&state)?
        .registry
        .clusters
        .history(&current.actor, id, page.page()?)
        .await?;
    Ok(Json(OperationPage::new(&paged)))
}

#[utoipa::path(
    post,
    path = "/clusters/merge",
    tag = "registry",
    request_body = MergeRequest,
    responses(
        (status = OK, description = "The cluster everything merged into", body = ClusterChangeResponse),
        (status = CONFLICT, description = "A cluster is retired or changed meanwhile", body = ErrorResponse),
    ),
)]
pub(crate) async fn merge(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<MergeRequest>,
) -> Result<Json<ClusterChangeResponse>, ApiError> {
    let ids = request
        .source_ids
        .iter()
        .map(|raw| parse_id::<ClusterId>(raw, "cluster"))
        .collect::<Result<Vec<_>, _>>()?;
    let target = request
        .target_id
        .as_deref()
        .map(|raw| parse_id::<ClusterId>(raw, "cluster"))
        .transpose()?;
    let made = accounts(&state)?
        .registry
        .clusters
        .merge(&current.actor, ids, target, &request.reason)
        .await?;
    Ok(Json(change(made)))
}

#[utoipa::path(
    post,
    path = "/clusters/{cluster_id}/split",
    tag = "registry",
    params(("cluster_id" = String, Path, description = "Cluster id")),
    request_body = SplitRequest,
    responses(
        (status = CREATED, description = "The new cluster of the split addresses", body = ClusterChangeResponse),
        (status = CONFLICT, description = "Some addresses are not in the cluster", body = ErrorResponse),
    ),
)]
pub(crate) async fn split(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
    Json(request): Json<SplitRequest>,
) -> Result<(StatusCode, Json<ClusterChangeResponse>), ApiError> {
    let id: ClusterId = parse_id(&raw, "cluster")?;
    let made = accounts(&state)?
        .registry
        .clusters
        .split(
            &current.actor,
            id,
            parse_addresses(&request.addresses)?,
            &request.reason,
        )
        .await?;
    Ok((StatusCode::CREATED, Json(change(made))))
}

#[utoipa::path(
    post,
    path = "/clusters/operations/{op_id}/revert",
    tag = "registry",
    params(("op_id" = String, Path, description = "Operation id from the history")),
    request_body = ReasonRequest,
    responses(
        (status = OK, description = "The revert operation", body = OperationResponse),
        (status = CONFLICT, description = "Already reverted, or later operations changed the same rows", body = ErrorResponse),
    ),
)]
pub(crate) async fn revert(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
    Json(request): Json<ReasonRequest>,
) -> Result<Json<OperationResponse>, ApiError> {
    let id: OperationId = parse_id(&raw, "operation")?;
    let op = accounts(&state)?
        .registry
        .clusters
        .revert(&current.actor, id, &request.reason)
        .await?;
    Ok(Json((&op).into()))
}

#[utoipa::path(
    post,
    path = "/attributions",
    tag = "registry",
    request_body = CreateAttributionRequest,
    responses(
        (status = CREATED, description = "The attribution, conflict is true when it was kept beside a rival", body = CreatedAttributionResponse),
        (status = CONFLICT, description = "The target already belongs to another entity, resend with accept_conflict", body = ErrorResponse),
    ),
)]
pub(crate) async fn create_attribution(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<CreateAttributionRequest>,
) -> Result<(StatusCode, Json<CreatedAttributionResponse>), ApiError> {
    let target = match request.target {
        TargetDto::Address { chain, address } => TargetInput::Address {
            chain_id: chain.resolve(&state)?,
            address,
        },
        TargetDto::Cluster { cluster_id } => TargetInput::Cluster {
            cluster_id: parse_id(&cluster_id, "cluster")?,
        },
    };
    let new = NewAttribution {
        target,
        entity_id: parse_id::<EntityId>(&request.entity_id, "entity")?,
        role: request.role,
        provenance: request.provenance.into(),
        valid_from: parse_time(request.valid_from.as_deref(), "valid_from")?,
        valid_to: parse_time(request.valid_to.as_deref(), "valid_to")?,
        accept_conflict: request.accept_conflict,
    };
    let created = accounts(&state)?
        .registry
        .attributions
        .create(&current.actor, &request.scope.input()?, new)
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedAttributionResponse {
            attribution: (&created.attribution).into(),
            conflict: created.conflict,
            operation_id: created.operation.id.to_string(),
        }),
    ))
}

#[utoipa::path(
    get,
    path = "/attributions/{attribution_id}",
    tag = "registry",
    params(("attribution_id" = String, Path, description = "Attribution id")),
    responses((status = OK, description = "The attribution", body = AttributionResponse)),
)]
pub(crate) async fn attribution(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
) -> Result<Json<AttributionResponse>, ApiError> {
    let id: AttributionId = parse_id(&raw, "attribution")?;
    let attribution = accounts(&state)?
        .registry
        .attributions
        .get(&current.actor, id)
        .await?;
    Ok(Json((&attribution).into()))
}

#[utoipa::path(
    delete,
    path = "/attributions/{attribution_id}",
    tag = "registry",
    params(("attribution_id" = String, Path, description = "Attribution id"), ReasonQuery),
    responses(
        (status = OK, description = "The attribution is retired, the operation can be reverted", body = OperationResponse),
        (status = CONFLICT, description = "Already retired", body = ErrorResponse),
    ),
)]
pub(crate) async fn retire_attribution(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
    Query(query): Query<ReasonQuery>,
) -> Result<Json<OperationResponse>, ApiError> {
    let id: AttributionId = parse_id(&raw, "attribution")?;
    let reason = query.reason.unwrap_or_else(|| "retired".to_owned());
    let op = accounts(&state)?
        .registry
        .attributions
        .retire(&current.actor, id, &reason)
        .await?;
    Ok(Json((&op).into()))
}

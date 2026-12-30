use std::{collections::HashMap, str::FromStr};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, patch, post},
};
use serde::Deserialize;
use utoipa::IntoParams;

use application::account::{LabelChange, NewLabel, NewLabels};
use domain::{
    account::{LabelId, LabelVersionId},
    eth::{AddressLabel, EthAddress},
};

use crate::{
    auth::{CurrentUser, accounts},
    dto::{
        account::{
            CreateLabelRequest, CreateLabelsRequest, LabelBatchResponse,
            LabelVersionDeletedResponse, LabelVersionResponse, UpdateLabelRequest,
            UserLabelResponse, parse_id, team_ids,
        },
        parse_address_maybe_on, parse_address_on,
    },
    routes::{ApiError, ErrorResponse},
    state::AppState,
};

const MAX_QUERIED_ADDRESSES: usize = 5_000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/labels", get(labels).post(create_label))
        .route("/labels/batch", post(create_labels))
        .route(
            "/labels/{label_id}",
            patch(update_label).delete(delete_label),
        )
        .route("/labels/{label_id}/versions", get(label_versions))
        .route(
            "/labels/{label_id}/versions/{version_id}",
            delete(delete_label_version),
        )
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LabelsQuery {
    chain_id: Option<u64>,
    addresses: Option<String>,
}

fn addresses(
    chain_id: Option<u64>,
    raw: Option<&str>,
) -> Result<Option<Vec<EthAddress>>, ApiError> {
    let Some(raw) = raw.map(str::trim).filter(|raw| !raw.is_empty()) else {
        return Ok(None);
    };
    let parsed = raw
        .split(',')
        .map(str::trim)
        .filter(|address| !address.is_empty())
        .map(|address| {
            parse_address_maybe_on(chain_id, address)
                .map_err(|message| ApiError::new(StatusCode::BAD_REQUEST, message))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if parsed.len() > MAX_QUERIED_ADDRESSES {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            format!("at most {MAX_QUERIED_ADDRESSES} addresses at a time"),
        ));
    }
    Ok(Some(parsed))
}

#[utoipa::path(
    get,
    path = "/labels",
    tag = "labels",
    params(LabelsQuery),
    responses(
        (status = OK, description = "Labels you can see: global ones, your own, your teams' and, with X-Canvas-Id, the canvas' own", body = Vec<UserLabelResponse>),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
    ),
)]
pub(crate) async fn labels(
    State(state): State<AppState>,
    current: CurrentUser,
    Query(query): Query<LabelsQuery>,
) -> Result<Json<Vec<UserLabelResponse>>, ApiError> {
    let addresses = addresses(query.chain_id, query.addresses.as_deref())?;
    let labels = accounts(&state)?
        .labels
        .visible(&current.actor, query.chain_id, addresses.as_deref())
        .await?;
    Ok(Json(labels.iter().map(UserLabelResponse::from).collect()))
}

#[utoipa::path(
    post,
    path = "/labels",
    tag = "labels",
    request_body = CreateLabelRequest,
    responses(
        (status = CREATED, description = "The label is on the address", body = UserLabelResponse),
        (status = CONFLICT, description = "The address already carries that label", body = ErrorResponse),
        (status = FORBIDDEN, description = "Team viewers, canvas viewers and non-curators on the global scope cannot add labels", body = ErrorResponse),
    ),
)]
pub(crate) async fn create_label(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<CreateLabelRequest>,
) -> Result<(StatusCode, Json<UserLabelResponse>), ApiError> {
    let scope = request.scope.input()?;
    let address = parse_address_on(request.chain_id, &request.address)
        .map_err(|message| ApiError::new(StatusCode::BAD_REQUEST, message))?;
    let label = accounts(&state)?
        .labels
        .create(
            &current.actor,
            NewLabel {
                scope,
                chain_id: request.chain_id,
                address,
                value: request.value,
                note: request.note,
                source: request.source.map(Into::into),
                share_with: team_ids(&request.share_with)?,
            },
        )
        .await?;
    Ok((StatusCode::CREATED, Json((&label).into())))
}

#[utoipa::path(
    post,
    path = "/labels/batch",
    tag = "labels",
    request_body = CreateLabelsRequest,
    responses(
        (status = OK, description = "One label put on many addresses, with the addresses that already carried it", body = LabelBatchResponse),
        (status = BAD_REQUEST, description = "A broken address or more than 5000 of them", body = ErrorResponse),
        (status = FORBIDDEN, description = "The scope is read-only to you", body = ErrorResponse),
    ),
)]
pub(crate) async fn create_labels(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<CreateLabelsRequest>,
) -> Result<Json<LabelBatchResponse>, ApiError> {
    let scope = request.scope.input()?;
    let addresses = request
        .addresses
        .iter()
        .map(|address| {
            parse_address_on(request.chain_id, address)
                .map_err(|message| ApiError::new(StatusCode::BAD_REQUEST, message))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let items = accounts(&state)?
        .labels
        .create_many(
            &current.actor,
            NewLabels {
                scope,
                chain_id: request.chain_id,
                addresses,
                value: request.value,
                note: request.note,
                source: request.source.map(Into::into),
                share_with: team_ids(&request.share_with)?,
            },
        )
        .await?;
    Ok(Json(LabelBatchResponse::new(items)))
}

#[utoipa::path(
    patch,
    path = "/labels/{label_id}",
    tag = "labels",
    params(("label_id" = String, Path, description = "Label id")),
    request_body = UpdateLabelRequest,
    responses((status = OK, description = "The changed label", body = UserLabelResponse)),
)]
pub(crate) async fn update_label(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
    Json(request): Json<UpdateLabelRequest>,
) -> Result<Json<UserLabelResponse>, ApiError> {
    let id = LabelId::from_str(&raw)
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, format!("{raw} is not a label id")))?;
    let label = accounts(&state)?
        .labels
        .update(
            &current.actor,
            id,
            LabelChange {
                value: request.value,
                note: request.note,
                source: request.source.map(Into::into),
                share_with: request.share_with.as_deref().map(team_ids).transpose()?,
            },
        )
        .await?;
    Ok(Json((&label).into()))
}

#[utoipa::path(
    delete,
    path = "/labels/{label_id}",
    tag = "labels",
    params(("label_id" = String, Path, description = "Label id")),
    responses((status = NO_CONTENT, description = "The label is gone")),
)]
pub(crate) async fn delete_label(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id: LabelId = parse_id(&raw, "label")?;
    accounts(&state)?.labels.delete(&current.actor, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/labels/{label_id}/versions",
    tag = "labels",
    params(("label_id" = String, Path, description = "Label id")),
    responses(
        (status = OK, description = "Every kept version of the label, newest first; the first one is what the label holds now", body = Vec<LabelVersionResponse>),
        (status = NOT_FOUND, description = "No label you can see has that id", body = ErrorResponse),
    ),
)]
pub(crate) async fn label_versions(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
) -> Result<Json<Vec<LabelVersionResponse>>, ApiError> {
    let id: LabelId = parse_id(&raw, "label")?;
    let versions = accounts(&state)?
        .labels
        .versions(&current.actor, id)
        .await?;
    Ok(Json(LabelVersionResponse::list(&versions)))
}

#[utoipa::path(
    delete,
    path = "/labels/{label_id}/versions/{version_id}",
    tag = "labels",
    params(
        ("label_id" = String, Path, description = "Label id"),
        ("version_id" = String, Path, description = "Version id"),
    ),
    responses(
        (status = OK, description = "The version is erased for good. Erasing the current version puts the label back to the newest one left; erasing the last one removes the label, and then label is null", body = LabelVersionDeletedResponse),
        (status = NOT_FOUND, description = "No such label or version", body = ErrorResponse),
        (status = CONFLICT, description = "The version the label would fall back to clashes with another label on the address", body = ErrorResponse),
        (status = FORBIDDEN, description = "The label is read-only to you", body = ErrorResponse),
    ),
)]
pub(crate) async fn delete_label_version(
    State(state): State<AppState>,
    current: CurrentUser,
    Path((raw_label, raw_version)): Path<(String, String)>,
) -> Result<Json<LabelVersionDeletedResponse>, ApiError> {
    let id: LabelId = parse_id(&raw_label, "label")?;
    let version: LabelVersionId = parse_id(&raw_version, "label version")?;
    let label = accounts(&state)?
        .labels
        .delete_version(&current.actor, id, version)
        .await?;
    Ok(Json(LabelVersionDeletedResponse {
        label: label.as_ref().map(UserLabelResponse::from),
    }))
}

pub async fn graph_labels(
    state: &AppState,
    user: Option<&application::account::User>,
    chain_id: u64,
    addresses: Vec<EthAddress>,
) -> HashMap<EthAddress, Vec<AddressLabel>> {
    let (Some(accounts), Some(user)) = (state.accounts(), user) else {
        return HashMap::new();
    };
    let mut found = match accounts.labels.for_graph(user, chain_id, &addresses).await {
        Ok(labels) => labels,
        Err(error) => {
            tracing::warn!("the graph goes out without your labels: {error}");
            HashMap::new()
        }
    };
    match accounts
        .registry
        .attributions
        .for_graph(user, chain_id, &addresses)
        .await
    {
        Ok(registry) => {
            for (address, labels) in registry {
                found.entry(address).or_default().extend(labels);
            }
        }
        Err(error) => tracing::warn!("the graph goes out without registry entities: {error}"),
    }
    found
}

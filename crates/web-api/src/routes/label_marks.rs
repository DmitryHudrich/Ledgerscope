use std::collections::{HashMap, HashSet};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get},
};

use application::account::LabelMark;
use domain::{account::LabelVersionId, eth::EthAddress};

use crate::{
    auth::{CurrentUser, accounts},
    dto::{
        account::parse_id,
        label_marks::{
            LabelMarkRequest, LabelMarkResponse, LabelMarkVersionResponse, LabelMarkVersionsQuery,
        },
        parse_address_on,
    },
    routes::{ApiError, ErrorResponse},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/label-marks", get(label_marks).put(set_label_mark))
        .route("/label-marks/versions", get(label_mark_versions))
        .route(
            "/label-marks/versions/{version_id}",
            delete(delete_label_mark_version),
        )
}

#[utoipa::path(
    get,
    path = "/label-marks",
    tag = "labels",
    responses(
        (status = OK, description = "Your display choices for labels that still exist: hidden ones and the main name of an address", body = Vec<LabelMarkResponse>),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
    ),
)]
pub(crate) async fn label_marks(
    State(state): State<AppState>,
    current: CurrentUser,
) -> Result<Json<Vec<LabelMarkResponse>>, ApiError> {
    let service = &accounts(&state)?.labels;
    let marks = service.marks(&current.actor).await?;
    if marks.is_empty() {
        return Ok(Json(Vec::new()));
    }
    let addresses: Vec<EthAddress> = marks
        .iter()
        .map(|mark| mark.address)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut existing: HashMap<(u64, EthAddress), HashSet<String>> = HashMap::new();
    for visible in service
        .visible(&current.actor, None, Some(&addresses))
        .await?
    {
        existing
            .entry((visible.label.chain_id, visible.label.address))
            .or_default()
            .insert(visible.label.value.into_inner());
    }
    let marked: HashSet<(u64, EthAddress)> = marks
        .iter()
        .map(|mark| (mark.chain_id, mark.address))
        .collect();
    for served in state.chains() {
        let chain_id = served.meta().chain_id;
        for label in served.labels().stored() {
            if marked.contains(&(chain_id, label.address)) {
                existing
                    .entry((chain_id, label.address))
                    .or_default()
                    .insert(label.value);
            }
        }
    }
    Ok(Json(
        marks
            .into_iter()
            .filter(|mark| {
                existing
                    .get(&(mark.chain_id, mark.address))
                    .is_some_and(|values| values.contains(&mark.value))
            })
            .map(LabelMarkResponse::from)
            .collect(),
    ))
}

#[utoipa::path(
    put,
    path = "/label-marks",
    tag = "labels",
    request_body = LabelMarkRequest,
    responses(
        (status = NO_CONTENT, description = "Hide a label from your views or make it the name of the address; both false clears the choice"),
        (status = BAD_REQUEST, description = "A broken address or value, or both flags at once", body = ErrorResponse),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
    ),
)]
pub(crate) async fn set_label_mark(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<LabelMarkRequest>,
) -> Result<StatusCode, ApiError> {
    let address = parse_address_on(request.chain_id, &request.address)
        .map_err(|message| ApiError::new(StatusCode::BAD_REQUEST, message))?;
    accounts(&state)?
        .labels
        .set_mark(
            current.actor.user.id,
            LabelMark {
                chain_id: request.chain_id,
                address,
                value: request.value,
                hidden: request.hidden,
                main: request.main,
                confidence: request.confidence,
                evidence: request.evidence,
            },
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/label-marks/versions",
    tag = "labels",
    params(LabelMarkVersionsQuery),
    responses(
        (status = OK, description = "Your past corrections of a provider label, the current one first", body = Vec<LabelMarkVersionResponse>),
        (status = BAD_REQUEST, description = "A broken address", body = ErrorResponse),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
    ),
)]
pub(crate) async fn label_mark_versions(
    State(state): State<AppState>,
    current: CurrentUser,
    Query(query): Query<LabelMarkVersionsQuery>,
) -> Result<Json<Vec<LabelMarkVersionResponse>>, ApiError> {
    let address = parse_address_on(query.chain_id, &query.address)
        .map_err(|message| ApiError::new(StatusCode::BAD_REQUEST, message))?;
    let versions = accounts(&state)?
        .labels
        .mark_versions(&current.actor, query.chain_id, address, &query.value)
        .await?;
    Ok(Json(LabelMarkVersionResponse::list(versions)))
}

#[utoipa::path(
    delete,
    path = "/label-marks/versions/{version_id}",
    tag = "labels",
    params(("version_id" = String, Path, description = "Version id")),
    responses(
        (status = NO_CONTENT, description = "The version is erased; the previous one applies again"),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
        (status = NOT_FOUND, description = "No such version of yours", body = ErrorResponse),
    ),
)]
pub(crate) async fn delete_label_mark_version(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(version_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let version = parse_id::<LabelVersionId>(&version_id, "version")?;
    accounts(&state)?
        .labels
        .delete_mark_version(&current.actor, version)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

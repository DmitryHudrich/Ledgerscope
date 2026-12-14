use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, patch, post},
};

use application::registry::{FieldPatch, NewField};
use domain::registry::{ClaimId, ClaimStatus, FieldId};

use crate::{
    auth::{CurrentUser, accounts},
    dto::{
        account::parse_id,
        registry::{
            AdoptUnknownRequest, AdoptedResponse, ClaimPage, ClaimResponse, ClaimsQuery,
            CreateFieldRequest, DecideClaimRequest, FieldResponse, PageQuery, RetiredResponse,
            SubmitClaimRequest, UnknownFieldResponse, UpdateFieldRequest,
        },
    },
    routes::{ApiError, ErrorResponse},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/identity/fields", get(fields).post(create_field))
        .route(
            "/identity/fields/{field_id}",
            patch(update_field).delete(retire_field),
        )
        .route("/identity/unknown-fields", get(unknown_fields))
        .route("/identity/unknown-fields/{key}", delete(retire_unknown))
        .route("/identity/unknown-fields/{key}/adopt", post(adopt_unknown))
        .route("/identity/claims", get(claims).post(submit_claim))
        .route("/identity/claims/{claim_id}/accept", post(accept_claim))
        .route("/identity/claims/{claim_id}/reject", post(reject_claim))
}

#[utoipa::path(
    get,
    path = "/identity/fields",
    tag = "identity",
    responses((status = OK, description = "Identity fields the forms are built from: global ones and your teams' ones", body = Vec<FieldResponse>)),
)]
pub(crate) async fn fields(
    State(state): State<AppState>,
    current: CurrentUser,
) -> Result<Json<Vec<FieldResponse>>, ApiError> {
    let fields = accounts(&state)?
        .registry
        .identity
        .fields(&current.actor)
        .await?;
    Ok(Json(fields.iter().map(FieldResponse::from).collect()))
}

#[utoipa::path(
    get,
    path = "/identity/unknown-fields",
    tag = "identity",
    responses((status = OK, description = "Fact keys that have live facts but no live field: sent by api clients before the field existed, or left behind by a retired field. Grouped by key and scope; sample values are hidden where you only read", body = Vec<UnknownFieldResponse>)),
)]
pub(crate) async fn unknown_fields(
    State(state): State<AppState>,
    current: CurrentUser,
) -> Result<Json<Vec<UnknownFieldResponse>>, ApiError> {
    let found = accounts(&state)?
        .registry
        .identity
        .unknown_fields(&current.actor)
        .await?;
    Ok(Json(found.iter().map(UnknownFieldResponse::from).collect()))
}

#[utoipa::path(
    post,
    path = "/identity/unknown-fields/{key}/adopt",
    tag = "identity",
    params(("key" = String, Path, description = "The unknown fact key")),
    request_body = AdoptUnknownRequest,
    responses(
        (status = OK, description = "Facts with that key now belong to the field; values the field rejects and scopes you cannot write stay unknown", body = AdoptedResponse),
        (status = BAD_REQUEST, description = "The field has another key", body = ErrorResponse),
        (status = NOT_FOUND, description = "No such live field", body = ErrorResponse),
    ),
)]
pub(crate) async fn adopt_unknown(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(key): Path<String>,
    Json(request): Json<AdoptUnknownRequest>,
) -> Result<Json<AdoptedResponse>, ApiError> {
    let field: FieldId = parse_id(&request.field_id, "field")?;
    let adopted = accounts(&state)?
        .registry
        .identity
        .adopt_unknown(&current.actor, &key, field)
        .await?;
    Ok(Json(AdoptedResponse {
        adopted: adopted.adopted,
        left: adopted.left,
    }))
}

#[utoipa::path(
    delete,
    path = "/identity/unknown-fields/{key}",
    tag = "identity",
    params(("key" = String, Path, description = "The unknown fact key")),
    responses((status = OK, description = "Live facts with that key in scopes you write are retired, they stay in storage", body = RetiredResponse)),
)]
pub(crate) async fn retire_unknown(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(key): Path<String>,
) -> Result<Json<RetiredResponse>, ApiError> {
    let retired = accounts(&state)?
        .registry
        .identity
        .retire_unknown(&current.actor, &key)
        .await?;
    Ok(Json(RetiredResponse { retired }))
}

#[utoipa::path(
    post,
    path = "/identity/fields",
    tag = "identity",
    request_body = CreateFieldRequest,
    responses(
        (status = CREATED, description = "The new field", body = FieldResponse),
        (status = CONFLICT, description = "The key is taken in this scope or globally", body = ErrorResponse),
    ),
)]
pub(crate) async fn create_field(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<CreateFieldRequest>,
) -> Result<(StatusCode, Json<FieldResponse>), ApiError> {
    let new = NewField {
        scope: request.scope.input()?,
        key: request.key,
        label: request.label,
        kind: request.kind,
        applies_to: request.applies_to,
        multiple: request.multiple,
        sensitive: request.sensitive,
        options: request.options,
        position: request.position,
    };
    let field = accounts(&state)?
        .registry
        .identity
        .create_field(&current.actor, new)
        .await?;
    Ok((StatusCode::CREATED, Json((&field).into())))
}

#[utoipa::path(
    patch,
    path = "/identity/fields/{field_id}",
    tag = "identity",
    params(("field_id" = String, Path, description = "Field id")),
    request_body = UpdateFieldRequest,
    responses(
        (status = OK, description = "The changed field", body = FieldResponse),
        (status = UNPROCESSABLE_ENTITY, description = "The key or kind of a field never changes", body = ErrorResponse),
    ),
)]
pub(crate) async fn update_field(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
    Json(request): Json<UpdateFieldRequest>,
) -> Result<Json<FieldResponse>, ApiError> {
    let id: FieldId = parse_id(&raw, "field")?;
    let patch = FieldPatch {
        key: request.key,
        kind: request.kind,
        label: request.label,
        applies_to: request.applies_to,
        multiple: request.multiple,
        sensitive: request.sensitive,
        options: request.options,
        position: request.position,
    };
    let field = accounts(&state)?
        .registry
        .identity
        .update_field(&current.actor, id, patch)
        .await?;
    Ok(Json((&field).into()))
}

#[utoipa::path(
    delete,
    path = "/identity/fields/{field_id}",
    tag = "identity",
    params(("field_id" = String, Path, description = "Field id")),
    responses((status = NO_CONTENT, description = "The field leaves the forms, its facts stay")),
)]
pub(crate) async fn retire_field(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id: FieldId = parse_id(&raw, "field")?;
    accounts(&state)?
        .registry
        .identity
        .retire_field(&current.actor, id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/identity/claims",
    tag = "identity",
    params(ClaimsQuery),
    responses((status = OK, description = "Claims from collectors, agents and providers, newest first", body = ClaimPage)),
)]
pub(crate) async fn claims(
    State(state): State<AppState>,
    current: CurrentUser,
    Query(query): Query<ClaimsQuery>,
) -> Result<Json<ClaimPage>, ApiError> {
    let status = query
        .status
        .as_deref()
        .filter(|raw| !raw.trim().is_empty())
        .map(str::parse::<ClaimStatus>)
        .transpose()
        .map_err(|message| ApiError::new(StatusCode::BAD_REQUEST, message))?;
    let page = PageQuery {
        limit: query.limit,
        cursor: query.cursor,
    }
    .page()?;
    let paged = accounts(&state)?
        .registry
        .claims
        .list(&current.actor, status, page)
        .await?;
    Ok(Json(ClaimPage::new(&paged)))
}

#[utoipa::path(
    post,
    path = "/identity/claims",
    tag = "identity",
    request_body = SubmitClaimRequest,
    responses(
        (status = CREATED, description = "The claim waits for review, or is accepted at once when its confidence clears the auto_accept threshold of the key's source", body = ClaimResponse),
    ),
)]
pub(crate) async fn submit_claim(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<SubmitClaimRequest>,
) -> Result<(StatusCode, Json<ClaimResponse>), ApiError> {
    let claim = accounts(&state)?
        .registry
        .claims
        .submit(&current.actor, &request.scope.input()?, request.claim)
        .await?;
    Ok((StatusCode::CREATED, Json((&claim).into())))
}

#[utoipa::path(
    post,
    path = "/identity/claims/{claim_id}/accept",
    tag = "identity",
    params(("claim_id" = String, Path, description = "Claim id")),
    request_body = DecideClaimRequest,
    responses(
        (status = OK, description = "The claim is applied, result_id names what it made", body = ClaimResponse),
        (status = CONFLICT, description = "Already decided, or the attribution meets a rival", body = ErrorResponse),
    ),
)]
pub(crate) async fn accept_claim(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
    Json(request): Json<DecideClaimRequest>,
) -> Result<Json<ClaimResponse>, ApiError> {
    let id: ClaimId = parse_id(&raw, "claim")?;
    let claim = accounts(&state)?
        .registry
        .claims
        .accept(&current.actor, id, &request.note)
        .await?;
    Ok(Json((&claim).into()))
}

#[utoipa::path(
    post,
    path = "/identity/claims/{claim_id}/reject",
    tag = "identity",
    params(("claim_id" = String, Path, description = "Claim id")),
    request_body = DecideClaimRequest,
    responses((status = OK, description = "The claim is rejected", body = ClaimResponse)),
)]
pub(crate) async fn reject_claim(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
    Json(request): Json<DecideClaimRequest>,
) -> Result<Json<ClaimResponse>, ApiError> {
    let id: ClaimId = parse_id(&raw, "claim")?;
    let claim = accounts(&state)?
        .registry
        .claims
        .reject(&current.actor, id, &request.note)
        .await?;
    Ok(Json((&claim).into()))
}

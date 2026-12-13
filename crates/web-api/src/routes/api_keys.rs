use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get},
};

use domain::registry::ApiKeyId;

use crate::{
    auth::{CurrentUser, accounts},
    dto::{
        account::parse_id,
        registry::{ApiKeyResponse, CreateApiKeyRequest, CreatedApiKeyResponse},
    },
    routes::{ApiError, ErrorResponse},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api-keys", get(api_keys).post(create_api_key))
        .route("/api-keys/{key_id}", delete(revoke_api_key))
}

#[utoipa::path(
    get,
    path = "/api-keys",
    tag = "api-keys",
    responses(
        (status = OK, description = "Your api keys, the tokens are never shown again", body = Vec<ApiKeyResponse>),
        (status = FORBIDDEN, description = "Keys are managed from a signed-in session", body = ErrorResponse),
    ),
)]
pub(crate) async fn api_keys(
    State(state): State<AppState>,
    current: CurrentUser,
) -> Result<Json<Vec<ApiKeyResponse>>, ApiError> {
    current.session_only()?;
    let keys = accounts(&state)?.api_keys.list(&current.user).await?;
    Ok(Json(keys.iter().map(ApiKeyResponse::from).collect()))
}

#[utoipa::path(
    post,
    path = "/api-keys",
    tag = "api-keys",
    request_body = CreateApiKeyRequest,
    responses(
        (status = CREATED, description = "The key and its token, shown this once", body = CreatedApiKeyResponse),
        (status = CONFLICT, description = "Too many live keys", body = ErrorResponse),
    ),
)]
pub(crate) async fn create_api_key(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<CreateApiKeyRequest>,
) -> Result<(StatusCode, Json<CreatedApiKeyResponse>), ApiError> {
    current.session_only()?;
    let minted = accounts(&state)?
        .api_keys
        .create(
            &current.user,
            &request.name,
            request.scope,
            request.source_kind.into(),
        )
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedApiKeyResponse {
            key: (&minted.key).into(),
            token: minted.token,
        }),
    ))
}

#[utoipa::path(
    delete,
    path = "/api-keys/{key_id}",
    tag = "api-keys",
    params(("key_id" = String, Path, description = "Api key id")),
    responses((status = NO_CONTENT, description = "The key stops working at once")),
)]
pub(crate) async fn revoke_api_key(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
) -> Result<StatusCode, ApiError> {
    current.session_only()?;
    let id: ApiKeyId = parse_id(&raw, "api key")?;
    accounts(&state)?.api_keys.revoke(&current.user, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

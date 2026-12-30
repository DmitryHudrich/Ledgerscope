use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, patch, post, put},
};
use serde::Deserialize;
use utoipa::IntoParams;

use application::account::{CaseEdit, CommentTarget, JournalPage, NewCase};
use domain::account::{CanvasId, CaseId, CasePriority, CommentId, TeamId, UserId};

use crate::{
    auth::{CurrentUser, accounts},
    dto::{
        account::{CanvasResponse, ShareRequest, ShareResponse, parse_id},
        cases::{
            CaseResponse, CommentResponse, CommentVersionResponse, CreateCaseRequest,
            CreateCommentRequest, LogEntryResponse, PreviewResponse, SharedAddressResponse,
            UpdateCaseRequest, UpdateCommentRequest, parse_day,
        },
        parse_address_maybe_on,
    },
    routes::{ApiError, ErrorResponse},
    state::AppState,
};

const LOG_PAGE: i64 = 50;
const MAX_LOG_PAGE: i64 = 500;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/cases", get(cases).post(create_case))
        .route(
            "/cases/{case_id}",
            get(case).patch(update_case).delete(delete_case),
        )
        .route("/cases/{case_id}/canvases", get(case_canvases))
        .route(
            "/cases/{case_id}/canvases/{canvas_id}",
            put(attach_canvas).delete(detach_canvas),
        )
        .route("/cases/{case_id}/guests", get(guests).put(invite_guest))
        .route("/cases/{case_id}/guests/{user_id}", delete(dismiss_guest))
        .route("/cases/{case_id}/previews", get(previews))
        .route("/cases/{case_id}/shared-addresses", get(shared_addresses))
        .route("/cases/{case_id}/comments", get(comments).post(add_comment))
        .route(
            "/cases/{case_id}/comments/{comment_id}",
            patch(update_comment).delete(delete_comment),
        )
        .route(
            "/cases/{case_id}/comments/{comment_id}/versions",
            get(comment_versions),
        )
        .route("/cases/{case_id}/log", get(case_log))
        .route("/teams/{team_id}/log", get(team_log))
        .route("/activity-log", get(own_log))
        .route("/canvases/{canvas_id}/exports", post(report_exported))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LogQuery {
    before: Option<i64>,
    limit: Option<i64>,
}

impl LogQuery {
    fn page(&self) -> JournalPage {
        JournalPage {
            before: self.before,
            limit: self.limit.unwrap_or(LOG_PAGE).clamp(1, MAX_LOG_PAGE),
        }
    }
}

fn case_id_of(raw: &str) -> Result<CaseId, ApiError> {
    parse_id(raw, "case")
}

fn parse_hash(raw: &str) -> Result<[u8; 32], ApiError> {
    raw.trim()
        .parse::<alloy_primitives::B256>()
        .map(|hash| hash.0)
        .map_err(|_| ApiError::bad_request(format!("{raw} is not a transaction hash")))
}

#[utoipa::path(
    get,
    path = "/cases",
    tag = "cases",
    responses(
        (status = OK, description = "Your cases and your teams' cases, open ones first", body = Vec<CaseResponse>),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
    ),
)]
pub(crate) async fn cases(
    State(state): State<AppState>,
    current: CurrentUser,
) -> Result<Json<Vec<CaseResponse>>, ApiError> {
    let cases = accounts(&state)?.cases.list(&current.user).await?;
    Ok(Json(cases.iter().map(CaseResponse::from).collect()))
}

#[utoipa::path(
    post,
    path = "/cases",
    tag = "cases",
    request_body = CreateCaseRequest,
    responses(
        (status = CREATED, description = "The new case", body = CaseResponse),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
        (status = FORBIDDEN, description = "Your role is too low", body = ErrorResponse),
        (status = CONFLICT, description = "The case is closed or was changed meanwhile", body = ErrorResponse),
    ),
)]
pub(crate) async fn create_case(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<CreateCaseRequest>,
) -> Result<(StatusCode, Json<CaseResponse>), ApiError> {
    let owner = request.owner.resolve(&current.user)?;
    let case = accounts(&state)?
        .cases
        .create(
            &current.user,
            NewCase {
                owner,
                title: request.title,
                description: request.description,
                priority: request.priority.map_or(CasePriority::Normal, Into::into),
            },
        )
        .await?;
    Ok((StatusCode::CREATED, Json((&case).into())))
}

#[utoipa::path(
    get,
    path = "/cases/{case_id}",
    tag = "cases",
    params(
        ("case_id" = String, Path, description = "Case id"),
    ),
    responses(
        (status = OK, description = "The case", body = CaseResponse),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
    ),
)]
pub(crate) async fn case(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(case_id): Path<String>,
) -> Result<Json<CaseResponse>, ApiError> {
    let case = accounts(&state)?
        .cases
        .open(&current.user, case_id_of(&case_id)?)
        .await?;
    Ok(Json((&case).into()))
}

#[utoipa::path(
    patch,
    path = "/cases/{case_id}",
    tag = "cases",
    params(
        ("case_id" = String, Path, description = "Case id"),
    ),
    request_body = UpdateCaseRequest,
    responses(
        (status = OK, description = "The changed case. Closing needs a resolution and, like reopening, the owner or a team admin", body = CaseResponse),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
        (status = FORBIDDEN, description = "Your role is too low", body = ErrorResponse),
        (status = CONFLICT, description = "The case is closed or was changed meanwhile", body = ErrorResponse),
    ),
)]
pub(crate) async fn update_case(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(case_id): Path<String>,
    Json(request): Json<UpdateCaseRequest>,
) -> Result<Json<CaseResponse>, ApiError> {
    let assignee = match request.assignee_id {
        None => None,
        Some(None) => Some(None),
        Some(Some(raw)) => Some(Some(parse_id::<UserId>(&raw, "user")?)),
    };
    let due_on = match request.due_on {
        None => None,
        Some(None) => Some(None),
        Some(Some(raw)) => Some(Some(parse_day(&raw)?)),
    };
    let case = accounts(&state)?
        .cases
        .update(
            &current.user,
            case_id_of(&case_id)?,
            CaseEdit {
                version: request.version,
                title: request.title,
                description: request.description,
                status: request.status.map(Into::into),
                priority: request.priority.map(Into::into),
                resolution: request.resolution,
                assignee,
                due_on,
            },
        )
        .await?;
    Ok(Json((&case).into()))
}

#[utoipa::path(
    delete,
    path = "/cases/{case_id}",
    tag = "cases",
    params(
        ("case_id" = String, Path, description = "Case id"),
    ),
    responses(
        (status = NO_CONTENT, description = "The case and its comments are gone, its canvases stay"),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
        (status = FORBIDDEN, description = "Your role is too low", body = ErrorResponse),
        (status = CONFLICT, description = "The case is closed or was changed meanwhile", body = ErrorResponse),
    ),
)]
pub(crate) async fn delete_case(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(case_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    accounts(&state)?
        .cases
        .delete(&current.user, case_id_of(&case_id)?)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/cases/{case_id}/canvases",
    tag = "cases",
    params(
        ("case_id" = String, Path, description = "Case id"),
    ),
    responses(
        (status = OK, description = "Canvases of the case", body = Vec<CanvasResponse>),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
    ),
)]
pub(crate) async fn case_canvases(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(case_id): Path<String>,
) -> Result<Json<Vec<CanvasResponse>>, ApiError> {
    let canvases = accounts(&state)?
        .cases
        .canvases(&current.user, case_id_of(&case_id)?)
        .await?;
    Ok(Json(canvases.iter().map(CanvasResponse::from).collect()))
}

#[utoipa::path(
    put,
    path = "/cases/{case_id}/canvases/{canvas_id}",
    tag = "cases",
    params(
        ("case_id" = String, Path, description = "Case id"),
        ("canvas_id" = String, Path, description = "Canvas id"),
    ),
    responses(
        (status = NO_CONTENT, description = "The canvas is in the case. It must have the same owner"),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
        (status = FORBIDDEN, description = "Your role is too low", body = ErrorResponse),
        (status = CONFLICT, description = "The case is closed or was changed meanwhile", body = ErrorResponse),
    ),
)]
pub(crate) async fn attach_canvas(
    State(state): State<AppState>,
    current: CurrentUser,
    Path((case_id, canvas_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    accounts(&state)?
        .cases
        .attach(
            &current.user,
            case_id_of(&case_id)?,
            parse_id::<CanvasId>(&canvas_id, "canvas")?,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete,
    path = "/cases/{case_id}/canvases/{canvas_id}",
    tag = "cases",
    params(
        ("case_id" = String, Path, description = "Case id"),
        ("canvas_id" = String, Path, description = "Canvas id"),
    ),
    responses(
        (status = NO_CONTENT, description = "The canvas left the case"),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
        (status = FORBIDDEN, description = "Your role is too low", body = ErrorResponse),
        (status = CONFLICT, description = "The case is closed or was changed meanwhile", body = ErrorResponse),
    ),
)]
pub(crate) async fn detach_canvas(
    State(state): State<AppState>,
    current: CurrentUser,
    Path((case_id, canvas_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    accounts(&state)?
        .cases
        .detach(
            &current.user,
            case_id_of(&case_id)?,
            parse_id::<CanvasId>(&canvas_id, "canvas")?,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/cases/{case_id}/guests",
    tag = "cases",
    params(
        ("case_id" = String, Path, description = "Case id"),
    ),
    responses(
        (status = OK, description = "People outside the team or the owner who were let into this case", body = Vec<ShareResponse>),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
        (status = FORBIDDEN, description = "Guests do not see other guests", body = ErrorResponse),
    ),
)]
pub(crate) async fn guests(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(case_id): Path<String>,
) -> Result<Json<Vec<ShareResponse>>, ApiError> {
    let guests = accounts(&state)?
        .cases
        .guests(&current.user, case_id_of(&case_id)?)
        .await?;
    Ok(Json(guests.iter().map(ShareResponse::from).collect()))
}

#[utoipa::path(
    put,
    path = "/cases/{case_id}/guests",
    tag = "cases",
    params(
        ("case_id" = String, Path, description = "Case id"),
    ),
    request_body = ShareRequest,
    responses(
        (status = OK, description = "The guest sees the case and all its canvases, edit also opens the canvases for changes. Team labels and the log stay hidden", body = ShareResponse),
        (status = NOT_FOUND, description = "No such case or no account with this email", body = ErrorResponse),
        (status = FORBIDDEN, description = "Only the owner and team admins invite", body = ErrorResponse),
    ),
)]
pub(crate) async fn invite_guest(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(case_id): Path<String>,
    Json(request): Json<ShareRequest>,
) -> Result<Json<ShareResponse>, ApiError> {
    let guest = accounts(&state)?
        .cases
        .invite(
            &current.user,
            case_id_of(&case_id)?,
            &request.email,
            request.access.into(),
        )
        .await?;
    Ok(Json((&guest).into()))
}

#[utoipa::path(
    delete,
    path = "/cases/{case_id}/guests/{user_id}",
    tag = "cases",
    params(
        ("case_id" = String, Path, description = "Case id"),
        ("user_id" = String, Path, description = "The guest, your own id to leave the case"),
    ),
    responses(
        (status = NO_CONTENT, description = "The guest lost the case"),
        (status = NOT_FOUND, description = "No such guest", body = ErrorResponse),
        (status = FORBIDDEN, description = "Your role is too low", body = ErrorResponse),
    ),
)]
pub(crate) async fn dismiss_guest(
    State(state): State<AppState>,
    current: CurrentUser,
    Path((case_id, user_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    accounts(&state)?
        .cases
        .dismiss(
            &current.user,
            case_id_of(&case_id)?,
            parse_id::<UserId>(&user_id, "user")?,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/cases/{case_id}/previews",
    tag = "cases",
    params(
        ("case_id" = String, Path, description = "Case id"),
    ),
    responses(
        (status = OK, description = "Small outlines of the last saved canvases: up to 80 points on a 1000 by 1000 square and the lines between them", body = Vec<PreviewResponse>),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
    ),
)]
pub(crate) async fn previews(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(case_id): Path<String>,
) -> Result<Json<Vec<PreviewResponse>>, ApiError> {
    let previews = accounts(&state)?
        .cases
        .previews(&current.user, case_id_of(&case_id)?)
        .await?;
    Ok(Json(previews.iter().map(PreviewResponse::from).collect()))
}

#[utoipa::path(
    get,
    path = "/cases/{case_id}/shared-addresses",
    tag = "cases",
    params(
        ("case_id" = String, Path, description = "Case id"),
    ),
    responses(
        (status = OK, description = "Addresses that the last saved versions of two or more canvases of the case have in common, 500 at most", body = Vec<SharedAddressResponse>),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
    ),
)]
pub(crate) async fn shared_addresses(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(case_id): Path<String>,
) -> Result<Json<Vec<SharedAddressResponse>>, ApiError> {
    let shared = accounts(&state)?
        .cases
        .shared_addresses(&current.user, case_id_of(&case_id)?)
        .await?;
    Ok(Json(
        shared.iter().map(SharedAddressResponse::from).collect(),
    ))
}

#[utoipa::path(
    get,
    path = "/cases/{case_id}/comments",
    tag = "cases",
    params(
        ("case_id" = String, Path, description = "Case id"),
    ),
    responses(
        (status = OK, description = "Comments of the case, newest first", body = Vec<CommentResponse>),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
    ),
)]
pub(crate) async fn comments(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(case_id): Path<String>,
) -> Result<Json<Vec<CommentResponse>>, ApiError> {
    let comments = accounts(&state)?
        .cases
        .comments(&current.user, case_id_of(&case_id)?)
        .await?;
    Ok(Json(comments.iter().map(CommentResponse::from).collect()))
}

#[utoipa::path(
    post,
    path = "/cases/{case_id}/comments",
    tag = "cases",
    params(
        ("case_id" = String, Path, description = "Case id"),
    ),
    request_body = CreateCommentRequest,
    responses(
        (status = CREATED, description = "The comment, on the case or on a canvas, an address or a transaction in it. check marks it as an open question", body = CommentResponse),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
        (status = FORBIDDEN, description = "Your role is too low", body = ErrorResponse),
        (status = CONFLICT, description = "The case is closed or was changed meanwhile", body = ErrorResponse),
    ),
)]
pub(crate) async fn add_comment(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(case_id): Path<String>,
    Json(request): Json<CreateCommentRequest>,
) -> Result<(StatusCode, Json<CommentResponse>), ApiError> {
    let target = CommentTarget {
        canvas: request
            .canvas_id
            .as_deref()
            .map(|raw| parse_id::<CanvasId>(raw, "canvas"))
            .transpose()?,
        chain_id: request.chain_id,
        address: request
            .address
            .as_deref()
            .map(|raw| parse_address_maybe_on(request.chain_id, raw).map_err(ApiError::bad_request))
            .transpose()?,
        tx_hash: request.tx_hash.as_deref().map(parse_hash).transpose()?,
    };
    let comment = accounts(&state)?
        .cases
        .add_comment(
            &current.user,
            case_id_of(&case_id)?,
            target,
            &request.body,
            request.check,
        )
        .await?;
    Ok((StatusCode::CREATED, Json((&comment).into())))
}

#[utoipa::path(
    patch,
    path = "/cases/{case_id}/comments/{comment_id}",
    tag = "cases",
    params(
        ("case_id" = String, Path, description = "Case id"),
        ("comment_id" = String, Path, description = "Comment id"),
    ),
    request_body = UpdateCommentRequest,
    responses(
        (status = OK, description = "The changed comment. Only the author edits the text, earlier texts are kept", body = CommentResponse),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
        (status = FORBIDDEN, description = "Your role is too low", body = ErrorResponse),
        (status = CONFLICT, description = "The case is closed or was changed meanwhile", body = ErrorResponse),
    ),
)]
pub(crate) async fn update_comment(
    State(state): State<AppState>,
    current: CurrentUser,
    Path((case_id, comment_id)): Path<(String, String)>,
    Json(request): Json<UpdateCommentRequest>,
) -> Result<Json<CommentResponse>, ApiError> {
    let comment = accounts(&state)?
        .cases
        .change_comment(
            &current.user,
            case_id_of(&case_id)?,
            parse_id::<CommentId>(&comment_id, "comment")?,
            request.body.as_deref(),
            request.check.map(|check| check.map(Into::into)),
        )
        .await?;
    Ok(Json((&comment).into()))
}

#[utoipa::path(
    delete,
    path = "/cases/{case_id}/comments/{comment_id}",
    tag = "cases",
    params(
        ("case_id" = String, Path, description = "Case id"),
        ("comment_id" = String, Path, description = "Comment id"),
    ),
    responses(
        (status = NO_CONTENT, description = "The comment is gone, its last text stays in the log"),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
        (status = FORBIDDEN, description = "Your role is too low", body = ErrorResponse),
        (status = CONFLICT, description = "The case is closed or was changed meanwhile", body = ErrorResponse),
    ),
)]
pub(crate) async fn delete_comment(
    State(state): State<AppState>,
    current: CurrentUser,
    Path((case_id, comment_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    accounts(&state)?
        .cases
        .delete_comment(
            &current.user,
            case_id_of(&case_id)?,
            parse_id::<CommentId>(&comment_id, "comment")?,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/cases/{case_id}/comments/{comment_id}/versions",
    tag = "cases",
    params(
        ("case_id" = String, Path, description = "Case id"),
        ("comment_id" = String, Path, description = "Comment id"),
    ),
    responses(
        (status = OK, description = "Earlier texts of the comment, newest first", body = Vec<CommentVersionResponse>),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
    ),
)]
pub(crate) async fn comment_versions(
    State(state): State<AppState>,
    current: CurrentUser,
    Path((case_id, comment_id)): Path<(String, String)>,
) -> Result<Json<Vec<CommentVersionResponse>>, ApiError> {
    let versions = accounts(&state)?
        .cases
        .comment_versions(
            &current.user,
            case_id_of(&case_id)?,
            parse_id::<CommentId>(&comment_id, "comment")?,
        )
        .await?;
    Ok(Json(
        versions.iter().map(CommentVersionResponse::from).collect(),
    ))
}

#[utoipa::path(
    get,
    path = "/cases/{case_id}/log",
    tag = "cases",
    params(
        ("case_id" = String, Path, description = "Case id"),
        LogQuery,
    ),
    responses(
        (status = OK, description = "What was done in the case, newest first", body = Vec<LogEntryResponse>),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
    ),
)]
pub(crate) async fn case_log(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(case_id): Path<String>,
    Query(query): Query<LogQuery>,
) -> Result<Json<Vec<LogEntryResponse>>, ApiError> {
    let log = accounts(&state)?
        .cases
        .log(&current.user, case_id_of(&case_id)?, query.page())
        .await?;
    Ok(Json(log.iter().map(LogEntryResponse::from).collect()))
}

#[utoipa::path(
    get,
    path = "/teams/{team_id}/log",
    tag = "cases",
    params(
        ("team_id" = String, Path, description = "Team id"),
        LogQuery,
    ),
    responses(
        (status = OK, description = "Everything done in the team, for its owner and admins", body = Vec<LogEntryResponse>),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
        (status = FORBIDDEN, description = "Your role is too low", body = ErrorResponse),
    ),
)]
pub(crate) async fn team_log(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(team_id): Path<String>,
    Query(query): Query<LogQuery>,
) -> Result<Json<Vec<LogEntryResponse>>, ApiError> {
    let team = parse_id::<TeamId>(&team_id, "team")?;
    let log = accounts(&state)?
        .cases
        .team_log(&current.user, team, query.page())
        .await?;
    Ok(Json(log.iter().map(LogEntryResponse::from).collect()))
}

#[utoipa::path(
    get,
    path = "/activity-log",
    tag = "cases",
    params(
        LogQuery,
    ),
    responses(
        (status = OK, description = "Your own actions, newest first", body = Vec<LogEntryResponse>),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
    ),
)]
pub(crate) async fn own_log(
    State(state): State<AppState>,
    current: CurrentUser,
    Query(query): Query<LogQuery>,
) -> Result<Json<Vec<LogEntryResponse>>, ApiError> {
    let log = accounts(&state)?
        .cases
        .own_log(&current.user, query.page())
        .await?;
    Ok(Json(log.iter().map(LogEntryResponse::from).collect()))
}

#[utoipa::path(
    post,
    path = "/canvases/{canvas_id}/exports",
    tag = "cases",
    params(
        ("canvas_id" = String, Path, description = "Canvas id"),
    ),
    responses(
        (status = NO_CONTENT, description = "The report export is in the activity log"),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
    ),
)]
pub(crate) async fn report_exported(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(canvas_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    accounts(&state)?
        .canvases
        .check_visible(&current.user, parse_id::<CanvasId>(&canvas_id, "canvas")?)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

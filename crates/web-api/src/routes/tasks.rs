use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get},
};

use crate::{
    auth::MaybeUser,
    dto::tasks::{StoppableKind, TaskResponse},
    routes::{ApiError, ErrorResponse},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/tasks", get(tasks))
        .route("/tasks/{kind}/{id}", delete(stop_task))
}

#[utoipa::path(
    get,
    path = "/tasks",
    tag = "monitor",
    responses((status = OK, description = "Background work of the server on every chain: rpc node checks, label lookups for a signed in user and rpc node discovery for a curator", body = Vec<TaskResponse>)),
)]
pub(crate) async fn tasks(
    State(state): State<AppState>,
    MaybeUser(user): MaybeUser,
) -> Json<Vec<TaskResponse>> {
    let mut tasks = Vec::new();
    for served in state.chains() {
        let chain_id = served.meta().chain_id;
        if let Some(user) = user.as_ref()
            && let Some(accounts) = state.accounts()
            && accounts.registry.gate.is_curator(user)
            && let Some(status) = served.raw().map(|archive| archive.status())
            && status.total > 0
        {
            tasks.push(TaskResponse::backfill(chain_id, status));
        }
        if let Some(user) = user.as_ref()
            && let Some(accounts) = state.accounts()
            && accounts.registry.gate.is_curator(user)
            && let Some(progress) = served.survey().map(|survey| survey.progress())
            && progress.total > 0
        {
            tasks.push(TaskResponse::survey(chain_id, progress));
        }
        if let Some(scan) = served.pool().scanning() {
            tasks.push(TaskResponse::nodes(chain_id, scan));
        }
        if user.is_some() {
            let progress = served.labels().progress();
            if progress.running || progress.total > 0 || progress.note.is_some() {
                tasks.push(TaskResponse::labels(chain_id, progress));
            }
        }
    }
    if let (Some(user), Some(accounts)) = (user.as_ref(), state.accounts())
        && accounts.registry.gate.is_curator(user)
        && let Some(shared) = accounts.shared_rpc.as_ref()
    {
        let mut jobs = shared.discovery_jobs();
        jobs.sort_by_key(|(chain_id, _)| *chain_id);
        tasks.extend(
            jobs.into_iter()
                .map(|(chain_id, job)| TaskResponse::discovery(chain_id, job)),
        );
    }
    Json(tasks)
}

#[utoipa::path(
    delete,
    path = "/tasks/{kind}/{id}",
    tag = "monitor",
    params(
        ("kind" = StoppableKind, Path, description = "What to stop"),
        ("id" = u64, Path, description = "Job id for scan and build, chain id for the rest"),
    ),
    responses(
        (status = NO_CONTENT, description = "The task was told to stop"),
        (status = FORBIDDEN, description = "Not a curator", body = ErrorResponse),
        (status = NOT_FOUND, description = "No such running task", body = ErrorResponse),
    ),
)]
pub(crate) async fn stop_task(
    State(state): State<AppState>,
    MaybeUser(user): MaybeUser,
    Path((kind, id)): Path<(StoppableKind, u64)>,
) -> Result<StatusCode, ApiError> {
    if let Some(accounts) = state.accounts()
        && !user
            .as_ref()
            .is_some_and(|user| accounts.registry.gate.is_curator(user))
    {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "only a curator can stop server tasks",
        ));
    }
    let chain = || state.chains().find(|served| served.meta().chain_id == id);
    let stopped = match kind {
        StoppableKind::Scan => state.scans().stop(id),
        StoppableKind::Build => state.builds().stop(id),
        StoppableKind::Backfill => chain()
            .and_then(|served| served.raw().map(|archive| archive.cancel()))
            .is_some(),
        StoppableKind::Survey => chain()
            .and_then(|served| served.survey().map(|survey| survey.cancel()))
            .is_some(),
        StoppableKind::Nodes => chain().map(|served| served.pool().stop_scan()).is_some(),
    };
    if stopped {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::new(StatusCode::NOT_FOUND, "no such running task"))
    }
}

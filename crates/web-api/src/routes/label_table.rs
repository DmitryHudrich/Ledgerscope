use axum::{
    Json, Router,
    extract::{Query, State},
    routing::{get, post},
};

use application::account::{BulkAction, LabelRow, ProviderLabel, label_page};
use domain::account::LabelId;

use crate::{
    auth::{CurrentUser, accounts},
    dto::{
        account::{parse_id, team_ids},
        label_table::{
            LabelBulkActionRequest, LabelBulkRequest, LabelBulkResponse, LabelTableQuery,
            LabelTableResponse, VersionCounts,
        },
    },
    routes::{ApiError, ErrorResponse},
    state::AppState,
};

const DEFAULT_PAGE: usize = 50;
const MAX_PAGE: usize = 500;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/label-table", get(label_table))
        .route("/label-table/bulk", post(bulk_labels))
}

#[utoipa::path(
    get,
    path = "/label-table",
    tag = "labels",
    params(LabelTableQuery),
    responses(
        (status = OK, description = "Your visible labels together with the stored provider ones, grouped by chain and address, with conflicting sources marked", body = LabelTableResponse),
        (status = BAD_REQUEST, description = "A broken filter", body = ErrorResponse),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
    ),
)]
pub(crate) async fn label_table(
    State(state): State<AppState>,
    current: CurrentUser,
    Query(pairs): Query<Vec<(String, String)>>,
) -> Result<Json<LabelTableResponse>, ApiError> {
    let query = LabelTableQuery::from_pairs(pairs)?;
    let filter = query.filter()?;
    let service = &accounts(&state)?.labels;
    let mut rows: Vec<LabelRow> = service
        .visible(
            &current.actor,
            match filter.chain_ids.as_slice() {
                [only] => Some(*only),
                _ => None,
            },
            None,
        )
        .await?
        .into_iter()
        .map(|label| LabelRow::Own(Box::new(label)))
        .collect();
    for served in state.chains() {
        let chain_id = served.meta().chain_id;
        if !filter.chain_ids.is_empty() && !filter.chain_ids.contains(&chain_id) {
            continue;
        }
        rows.extend(served.labels().stored().into_iter().map(|label| {
            LabelRow::Provider(ProviderLabel {
                chain_id,
                address: label.address,
                value: label.value,
                source: label.source,
                warning: label.warning,
                fetched_at: label.fetched_at,
            })
        }));
    }
    let page = label_page(
        rows,
        &filter,
        query.offset.unwrap_or_default(),
        query.limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE),
    );
    let authors = service.authors(&page.authors).await?;
    let shown: Vec<LabelId> = page
        .groups
        .iter()
        .flat_map(|group| &group.rows)
        .filter_map(|(row, _)| match row {
            LabelRow::Own(visible) => Some(visible.label.id),
            LabelRow::Provider(_) => None,
        })
        .collect();
    let counts = VersionCounts {
        own: service.version_counts(&shown).await?.into_iter().collect(),
        provided: service
            .mark_version_counts(&current.actor)
            .await?
            .into_iter()
            .map(|(chain_id, address, value, total)| ((chain_id, address, value), total))
            .collect(),
    };
    Ok(Json(LabelTableResponse::new(page, authors, &counts)))
}

#[utoipa::path(
    post,
    path = "/label-table/bulk",
    tag = "labels",
    request_body = LabelBulkRequest,
    responses(
        (status = OK, description = "One action on many of your labels; each label is checked on its own and the refused ones are listed", body = LabelBulkResponse),
        (status = BAD_REQUEST, description = "A broken id or more than 5000 of them", body = ErrorResponse),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
    ),
)]
pub(crate) async fn bulk_labels(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<LabelBulkRequest>,
) -> Result<Json<LabelBulkResponse>, ApiError> {
    let ids = request
        .ids
        .iter()
        .map(|id| parse_id::<LabelId>(id, "label"))
        .collect::<Result<Vec<_>, _>>()?;
    let action = match request.action {
        LabelBulkActionRequest::Delete => BulkAction::Delete,
        LabelBulkActionRequest::Share { team_ids: teams } => BulkAction::Share(team_ids(&teams)?),
        LabelBulkActionRequest::Move { scope } => BulkAction::Move(scope.input()?),
        LabelBulkActionRequest::Source { source } => BulkAction::Source(source.into()),
    };
    let outcomes = accounts(&state)?
        .labels
        .bulk(&current.actor, ids, action)
        .await?;
    Ok(Json(LabelBulkResponse::new(outcomes)))
}

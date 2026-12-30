use std::collections::BTreeMap;

use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    routing::{get, post},
};

use application::eth::FetchRequest;

use crate::{
    auth::CurrentUser,
    dto::{
        label_sources::{
            ControlLabelsRequest, FetchLabelsRequest, LabelSourcesQuery, LabelSourcesResponse,
            ProgressQuery, ProgressResponse, ProviderResponse, SourcedLabelResponse,
            StoredLabelsRequest, StoredLabelsResponse,
        },
        parse_address_on,
    },
    routes::{ApiError, ErrorResponse, chain},
    state::AppState,
};

const DEFAULT_PAGE: usize = 200;
const MAX_PAGE: usize = 1_000;
const MAX_FETCH_ADDRESSES: usize = 5_000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/label-sources", get(label_sources))
        .route("/label-sources/fetch", post(fetch))
        .route("/label-sources/control", post(control))
        .route("/label-sources/labels", post(stored_labels))
        .route("/label-sources/progress", get(progress))
}

#[utoipa::path(
    get,
    path = "/label-sources",
    tag = "labels",
    params(LabelSourcesQuery),
    responses(
        (status = OK, description = "The labels the chain's providers gave, each with its source, and the providers themselves", body = LabelSourcesResponse),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
        (status = NOT_FOUND, description = "The chain is not served here", body = ErrorResponse),
    ),
)]
pub(crate) async fn label_sources(
    State(state): State<AppState>,
    _current: CurrentUser,
    Query(query): Query<LabelSourcesQuery>,
) -> Result<Json<LabelSourcesResponse>, ApiError> {
    let chain = chain(&state, query.chain.as_deref())?;
    let provider = chain.labels();

    let mut stored = provider.stored();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for label in &stored {
        *counts.entry(label.source.clone()).or_default() += 1;
    }
    let providers: Vec<ProviderResponse> = provider
        .providers()
        .into_iter()
        .map(|info| {
            let labels = counts.get(&info.name).copied().unwrap_or_default();
            ProviderResponse::new(info, labels)
        })
        .collect();

    let wanted = query
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty());
    let search = query
        .q
        .as_deref()
        .map(|text| text.trim().to_lowercase())
        .filter(|text| !text.is_empty());
    stored.retain(|label| {
        wanted.is_none_or(|name| label.source == name)
            && search.as_deref().is_none_or(|text| {
                label.value.to_lowercase().contains(text)
                    || label.address.to_string().to_lowercase().contains(text)
                    || label.address.tron_base58().to_lowercase().contains(text)
            })
    });
    stored.sort_by(|left, right| {
        left.address
            .to_string()
            .cmp(&right.address.to_string())
            .then_with(|| left.source.cmp(&right.source))
            .then_with(|| left.value.cmp(&right.value))
    });

    let total = stored.len();
    let offset = query.offset.unwrap_or_default();
    let limit = query.limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
    let labels = stored
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(SourcedLabelResponse::from)
        .collect();

    Ok(Json(LabelSourcesResponse::new(
        chain.meta().chain_id,
        total,
        providers,
        labels,
        provider.progress().into(),
    )))
}

#[utoipa::path(
    post,
    path = "/label-sources/fetch",
    tag = "labels",
    request_body = FetchLabelsRequest,
    responses(
        (status = ACCEPTED, description = "The addresses are queued and asked in the background at the pace of each provider; without force only the never asked ones are, with force every one is asked again", body = ProgressResponse),
        (status = BAD_REQUEST, description = "A broken address, too many of them or a provider that cannot be asked", body = ErrorResponse),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
        (status = NOT_FOUND, description = "The chain is not served here", body = ErrorResponse),
    ),
)]
pub(crate) async fn fetch(
    State(state): State<AppState>,
    _current: CurrentUser,
    Json(request): Json<FetchLabelsRequest>,
) -> Result<(StatusCode, Json<ProgressResponse>), ApiError> {
    let chain = chain(&state, request.chain.as_deref())?;
    if request.addresses.len() > MAX_FETCH_ADDRESSES {
        return Err(ApiError::bad_request(format!(
            "at most {MAX_FETCH_ADDRESSES} addresses at a time"
        )));
    }
    let addresses = request
        .addresses
        .iter()
        .map(|address| {
            parse_address_on(chain.meta().chain_id, address).map_err(ApiError::bad_request)
        })
        .collect::<Result<Vec<_>, _>>()?;

    let progress = chain
        .labels()
        .fetch(FetchRequest {
            addresses,
            force: request.force,
            provider: request
                .provider
                .map(|name| name.trim().to_owned())
                .filter(|name| !name.is_empty()),
        })
        .await
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    Ok((StatusCode::ACCEPTED, Json(progress.into())))
}

#[utoipa::path(
    post,
    path = "/label-sources/labels",
    tag = "labels",
    request_body = StoredLabelsRequest,
    responses(
        (status = OK, description = "The labels already stored for these addresses, each with its source; nothing is asked from a provider", body = StoredLabelsResponse),
        (status = BAD_REQUEST, description = "A broken address or too many of them", body = ErrorResponse),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
        (status = NOT_FOUND, description = "The chain is not served here", body = ErrorResponse),
    ),
)]
pub(crate) async fn stored_labels(
    State(state): State<AppState>,
    _current: CurrentUser,
    Json(request): Json<StoredLabelsRequest>,
) -> Result<Json<StoredLabelsResponse>, ApiError> {
    let chain = chain(&state, request.chain.as_deref())?;
    if request.addresses.len() > MAX_FETCH_ADDRESSES {
        return Err(ApiError::bad_request(format!(
            "at most {MAX_FETCH_ADDRESSES} addresses at a time"
        )));
    }
    let addresses = request
        .addresses
        .iter()
        .map(|address| {
            parse_address_on(chain.meta().chain_id, address).map_err(ApiError::bad_request)
        })
        .collect::<Result<Vec<_>, _>>()?;

    let found = chain
        .labels()
        .fetch_labels_for(&addresses)
        .await
        .map_err(|error| ApiError::new(StatusCode::BAD_GATEWAY, error.to_string()))?;
    let labels = found
        .into_iter()
        .flat_map(|(address, labels)| {
            labels
                .into_iter()
                .map(move |label| SourcedLabelResponse::new(&address, &label))
        })
        .collect();
    Ok(Json(StoredLabelsResponse::new(
        chain.meta().chain_id,
        labels,
    )))
}

#[utoipa::path(
    get,
    path = "/label-sources/progress",
    tag = "labels",
    params(ProgressQuery),
    responses(
        (status = OK, description = "How far the running or the last refetch got", body = ProgressResponse),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
        (status = NOT_FOUND, description = "The chain is not served here", body = ErrorResponse),
    ),
)]
pub(crate) async fn progress(
    State(state): State<AppState>,
    _current: CurrentUser,
    Query(query): Query<ProgressQuery>,
) -> Result<Json<ProgressResponse>, ApiError> {
    let chain = chain(&state, query.chain.as_deref())?;
    Ok(Json(chain.labels().progress().into()))
}

#[utoipa::path(
    post,
    path = "/label-sources/control",
    tag = "labels",
    request_body = ControlLabelsRequest,
    responses(
        (status = OK, description = "The label lookups of the chain are paused, resumed or cancelled; what was already answered stays stored", body = ProgressResponse),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
        (status = NOT_FOUND, description = "The chain is not served here", body = ErrorResponse),
    ),
)]
pub(crate) async fn control(
    State(state): State<AppState>,
    _current: CurrentUser,
    Json(request): Json<ControlLabelsRequest>,
) -> Result<Json<ProgressResponse>, ApiError> {
    let chain = chain(&state, request.chain.as_deref())?;
    chain.labels().control(request.action.into());
    Ok(Json(chain.labels().progress().into()))
}

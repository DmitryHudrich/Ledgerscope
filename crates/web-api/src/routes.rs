pub(crate) mod api_keys;
pub(crate) mod auth;
pub(crate) mod canvases;
pub(crate) mod cases;
pub(crate) mod categories;
pub(crate) mod entities;
pub(crate) mod graph_entities;
pub(crate) mod identity;
pub(crate) mod info;
pub(crate) mod label_marks;
pub(crate) mod label_sources;
pub(crate) mod label_table;
pub(crate) mod labels;
pub(crate) mod monitor;
pub(crate) mod passages;
pub(crate) mod raw;
pub(crate) mod registry;
pub(crate) mod risk;
pub(crate) mod rpc_nodes;
pub(crate) mod rpc_pool;
pub(crate) mod screener;
pub(crate) mod tasks;
pub(crate) mod teams;
pub(crate) mod tls;
pub(crate) mod valuations;

use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, OpenApi, ToSchema};
use utoipa_scalar::{Scalar, Servable};

use application::account::{AccountError, User};
use application::crossings::blocks_between;
use application::eth::{
    Exploration, ExploreError, ExploreRequest, GraphRoot, MAX_ORIGINS, RpcPlan, SpanChoice,
    TraceRequest,
};
use application::registry::Actor;
use application::taint::{self, TaintPolicy};
use domain::{chain::wrapped_native, eth::BlockRange};

use crate::{
    auth::{MaybeActor, MaybeUser},
    dto::{
        ChainsResponse, CoverageResponse, DatasetResponse, GraphRequest, GraphResponse,
        HistogramResponse, RpcConfirmationResponse, ScopeRequest, parse_address_on,
        taint::{TaintGraphResponse, TaintRequest},
    },
    openapi::ApiDoc,
    state::{AppState, ChainState},
};

const DEFAULT_BUCKETS: u32 = 120;
const MAX_BUCKETS: u32 = 1_000;
const DEFAULT_REACH_DAYS: u64 = 7;
const MAX_REACH_DAYS: u64 = 90;

pub fn router(state: AppState) -> Router {
    let max_document_bytes = state.accounts().map_or(1024 * 1024, |accounts| {
        accounts.canvases.max_document_bytes()
    });

    Router::new()
        .merge(auth::router())
        .merge(teams::router())
        .merge(canvases::router(max_document_bytes))
        .merge(cases::router())
        .merge(info::router())
        .merge(labels::router())
        .merge(label_sources::router())
        .merge(label_marks::router())
        .merge(label_table::router())
        .merge(registry::router())
        .merge(risk::router())
        .merge(entities::router())
        .merge(graph_entities::router())
        .merge(identity::router())
        .merge(categories::router())
        .merge(api_keys::router())
        .merge(monitor::router())
        .merge(passages::router())
        .merge(raw::router())
        .merge(rpc_nodes::router())
        .merge(rpc_pool::router())
        .merge(screener::router())
        .merge(tasks::router())
        .merge(tls::router())
        .merge(valuations::router())
        .merge(Scalar::with_url("/scalar", ApiDoc::openapi()))
        .route("/", get(index))
        .route("/openapi.json", get(openapi))
        .route("/chains", get(chains))
        .route("/graph", post(graph))
        .route("/graph/taint", post(taint_graph))
        .route("/coverage", get(coverage))
        .route("/coverage/aligned", get(aligned))
        .route("/head", get(head))
        .route("/coverage/histogram", get(histogram))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::journal::record,
        ))
        .with_state(state)
}

async fn index() -> Html<&'static str> {
    Html("<h1>Hello, World!</h1>")
}

async fn openapi() -> Json<utoipa::openapi::OpenApi> {
    Json(ApiDoc::openapi())
}

#[derive(Serialize, ToSchema)]
pub struct ErrorResponse {
    error: String,
    #[schema(example = "not_found")]
    code: &'static str,
}

pub(crate) fn error_code(status: StatusCode) -> &'static str {
    match status {
        StatusCode::BAD_REQUEST => "invalid",
        StatusCode::UNAUTHORIZED => "unauthenticated",
        StatusCode::FORBIDDEN => "forbidden",
        StatusCode::NOT_FOUND => "not_found",
        StatusCode::CONFLICT => "conflict",
        StatusCode::PAYLOAD_TOO_LARGE => "too_large",
        StatusCode::UNPROCESSABLE_ENTITY => "unprocessable",
        StatusCode::TOO_MANY_REQUESTS => "rate_limited",
        StatusCode::BAD_GATEWAY => "upstream",
        StatusCode::SERVICE_UNAVAILABLE => "unavailable",
        status if status.is_server_error() => "internal",
        _ => "error",
    }
}

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    pub fn status(&self) -> StatusCode {
        self.status
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub(crate) fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    pub(crate) fn unavailable(message: impl Into<String>) -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, message)
    }

    pub(crate) fn too_many(message: impl Into<String>) -> Self {
        Self::new(StatusCode::TOO_MANY_REQUESTS, message)
    }

    pub(crate) fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, message)
    }

    pub(crate) fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message: message.into(),
        }
    }

    fn upstream(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_GATEWAY,
            message: message.into(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(ErrorResponse {
                error: self.message,
                code: error_code(self.status),
            }),
        )
            .into_response()
    }
}

impl From<AccountError> for ApiError {
    fn from(error: AccountError) -> Self {
        let status = match &error {
            AccountError::Invalid(_) => StatusCode::BAD_REQUEST,
            AccountError::Unauthenticated => StatusCode::UNAUTHORIZED,
            AccountError::Forbidden(_) => StatusCode::FORBIDDEN,
            AccountError::NotFound(_) => StatusCode::NOT_FOUND,
            AccountError::Conflict(_) => StatusCode::CONFLICT,
            AccountError::Unprocessable(_) => StatusCode::UNPROCESSABLE_ENTITY,
            AccountError::Storage(cause) => {
                tracing::error!("account storage failed: {cause}");
                return Self::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "storage failed, try again",
                );
            }
        };
        Self::new(status, error.to_string())
    }
}

impl From<ExploreError> for ApiError {
    fn from(error: ExploreError) -> Self {
        match error {
            ExploreError::Io(error) => Self::upstream(error.to_string()),
            other => Self::bad_request(other.to_string()),
        }
    }
}

pub(crate) fn chain<'a>(
    state: &'a AppState,
    selector: Option<&str>,
) -> Result<&'a ChainState, ApiError> {
    state.chain(selector).ok_or_else(|| {
        ApiError::not_found(format!(
            "chain {} is not served here, see /chains",
            selector.unwrap_or_default()
        ))
    })
}

#[utoipa::path(
    get,
    path = "/chains",
    tag = "chains",
    responses(
        (status = OK, description = "Every chain this server explores", body = ChainsResponse),
    ),
)]
pub(crate) async fn chains(State(state): State<AppState>) -> Json<ChainsResponse> {
    Json(ChainsResponse::new(&state))
}

#[utoipa::path(
    post,
    path = "/graph",
    tag = "graph",
    request_body = GraphRequest,
    responses(
        (status = OK, description = "The address graph over the asked span", body = GraphResponse),
        (status = CONFLICT, description = "Part of the span is not indexed, resend with confirm_rpc", body = RpcConfirmationResponse),
        (status = BAD_REQUEST, description = "The request is malformed or over the limits", body = ErrorResponse),
        (status = NOT_FOUND, description = "The chain is not served here", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "Clickhouse or the node did not answer", body = ErrorResponse),
    ),
)]
pub(crate) async fn graph(
    State(state): State<AppState>,
    MaybeUser(user): MaybeUser,
    Json(request): Json<GraphRequest>,
) -> Result<Response, ApiError> {
    let personal = state.personal_rpc(user.as_ref()).await;
    personal
        .scope(explore_graph(&state, user.as_ref(), request))
        .await
}

async fn explore_graph(
    state: &AppState,
    user: Option<&User>,
    request: GraphRequest,
) -> Result<Response, ApiError> {
    let (chain, asked) = asked(state, &request).await?;
    let span = asked.span();

    match chain.explorer().explore(asked).await? {
        Exploration::Graph(graph) => {
            let addresses = graph.nodes().iter().map(|node| *node.address()).collect();
            let mine = labels::graph_labels(state, user, chain.meta().chain_id, addresses).await;
            Ok(Json(GraphResponse::new(&graph, span, &mine)).into_response())
        }
        Exploration::RpcNeeded(plan) => Ok(confirmation(&plan, span)),
    }
}

pub(crate) async fn asked<'a>(
    state: &'a AppState,
    request: &GraphRequest,
) -> Result<(&'a ChainState, ExploreRequest), ApiError> {
    let selector = request.chain.as_ref().map(|chain| chain.selector());
    let chain = chain(state, selector.as_deref())?;
    let asked = explore_request(chain.meta().chain_id, request)?;
    ensure_mined(chain, request).await?;
    Ok((chain, asked))
}

pub(crate) fn confirmation(plan: &RpcPlan, span: BlockRange) -> Response {
    (
        StatusCode::CONFLICT,
        Json(RpcConfirmationResponse::new(plan, span)),
    )
        .into_response()
}

async fn ensure_mined(chain: &ChainState, request: &GraphRequest) -> Result<(), ApiError> {
    let highest = highest_wanted(request);
    match chain.head_block().await {
        Some(head) if highest > head => Err(ApiError::bad_request(format!(
            "to_block {highest} is past the head of {} ({head})",
            chain.meta().name
        ))),
        _ => Ok(()),
    }
}

fn explore_request(chain_id: u64, request: &GraphRequest) -> Result<ExploreRequest, ApiError> {
    let spans = request_spans(request)?;
    let choices: Vec<SpanChoice> = request
        .ranges
        .iter()
        .map(|range| SpanChoice {
            source: range.source.into(),
            exact: range.exact,
        })
        .collect();
    if let ScopeRequest::Blocks = request.scope {
        return Ok(ExploreRequest::blocks(spans, request.confirm_rpc).with_choices(choices));
    }

    let mut roots = Vec::with_capacity(request.roots.len());
    for root in &request.roots {
        roots.push(GraphRoot::new(
            parse_address_on(chain_id, &root.address).map_err(ApiError::bad_request)?,
            root.depth,
        ));
    }

    Ok(ExploreRequest::with_spans(roots, spans, request.confirm_rpc).with_choices(choices))
}

fn request_spans(request: &GraphRequest) -> Result<Vec<BlockRange>, ApiError> {
    if request.ranges.is_empty() {
        if request.from_block > request.to_block {
            return Err(ApiError::bad_request(
                "from_block must not be above to_block",
            ));
        }
        return Ok(vec![BlockRange::new(request.from_block, request.to_block)]);
    }

    let mut spans = Vec::with_capacity(request.ranges.len());
    for range in &request.ranges {
        if range.from_block > range.to_block {
            return Err(ApiError::bad_request(
                "each range's from_block must not be above its to_block",
            ));
        }
        spans.push(BlockRange::new(range.from_block, range.to_block));
    }
    Ok(spans)
}

fn highest_wanted(request: &GraphRequest) -> u64 {
    request
        .ranges
        .iter()
        .map(|range| range.to_block)
        .max()
        .unwrap_or(request.to_block)
}

#[utoipa::path(
    post,
    path = "/graph/taint",
    tag = "graph",
    request_body = TaintRequest,
    responses(
        (status = OK, description = "Taint around the roots by haircut, fifo or poison, with the exposure per asset and category and the verdicts of a versioned rule set: forward follows their funds out, backward finds where the funds they received came from, both does the two in one graph", body = TaintGraphResponse),
        (status = CONFLICT, description = "Part of the span is not indexed, resend with confirm_rpc", body = RpcConfirmationResponse),
        (status = BAD_REQUEST, description = "The request is malformed or over the limits", body = ErrorResponse),
        (status = NOT_FOUND, description = "The chain is not served here", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "Clickhouse or the node did not answer", body = ErrorResponse),
    ),
)]
pub(crate) async fn taint_graph(
    State(state): State<AppState>,
    MaybeActor(actor): MaybeActor,
    Json(request): Json<TaintRequest>,
) -> Result<Response, ApiError> {
    let personal = state
        .personal_rpc(actor.as_ref().map(|actor| &actor.user))
        .await;
    personal
        .scope(trace_taint(&state, actor.as_ref(), request))
        .await
}

async fn trace_taint(
    state: &AppState,
    actor: Option<&Actor>,
    request: TaintRequest,
) -> Result<Response, ApiError> {
    if let ScopeRequest::Blocks = request.graph.scope {
        return Err(ApiError::bad_request(
            "taint starts from roots, not from a block sweep",
        ));
    }
    let (chain, asked) = asked(state, &request.graph).await?;
    let span = asked.span();

    let min_share_bps = request
        .min_share_bps
        .unwrap_or(TaintPolicy::default().min_share_bps)
        .min(taint::FULL_SHARE_BPS);
    let mut stops = Vec::with_capacity(request.stops.len());
    for stop in &request.stops {
        stops.push(parse_address_on(chain.meta().chain_id, stop).map_err(ApiError::bad_request)?);
    }
    let defaults = TraceRequest::default();
    let taint = TraceRequest {
        policy: TaintPolicy {
            min_share_bps,
            method: request.method.into(),
        },
        compare: request.compare,
        stops,
        wrapped_native: wrapped_native(chain.meta().chain_id),
        direction: request.direction.into(),
        max_origins: request
            .max_origins
            .unwrap_or(defaults.max_origins)
            .clamp(1, MAX_ORIGINS),
    };

    let chain_id = chain.meta().chain_id;
    let rules = crate::risk::rule_set(state, actor, request.rule_set.as_deref()).await?;
    let marker = crate::risk::markers(state, chain_id, actor).await?;

    let reach_secs = request
        .reach_days
        .unwrap_or(DEFAULT_REACH_DAYS)
        .clamp(1, MAX_REACH_DAYS)
        * 86_400;
    let across = if request.follow_bridges.unwrap_or(true) {
        state
            .across(chain_id, request.bridge_dataset, reach_secs, actor)
            .await?
    } else {
        None
    };

    match chain
        .explorer()
        .trace(asked, taint, &marker, across.as_ref())
        .await?
    {
        Exploration::Graph(traced) => {
            let mut mine = HashMap::new();
            for leg in traced.chains() {
                let addresses = leg
                    .graph
                    .nodes()
                    .iter()
                    .map(|node| *node.address())
                    .collect();
                let user = actor.map(|actor| &actor.user);
                mine.insert(
                    leg.chain,
                    labels::graph_labels(state, user, leg.chain, addresses).await,
                );
            }
            Ok(Json(TaintGraphResponse::new(
                &traced,
                span,
                &mine,
                min_share_bps,
                request.method.into(),
                &rules,
            ))
            .into_response())
        }
        Exploration::RpcNeeded(plan) => Ok(confirmation(&plan, span)),
    }
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ChainQuery {
    chain: Option<String>,
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AlignedQuery {
    chain: Option<String>,
    to: String,
    from_block: u64,
    to_block: u64,
}

#[derive(Serialize, ToSchema)]
pub struct AlignedResponse {
    chain_id: u64,
    from_block: u64,
    to_block: u64,
    from_time: u64,
    to_time: u64,
}

async fn time_on(chain: &ChainState, block: u64) -> Result<u64, ApiError> {
    chain
        .rpc_source()
        .block_time(block)
        .await
        .map_err(|error| ApiError::upstream(error.to_string()))?
        .ok_or_else(|| ApiError::upstream("the node named no block time"))
}

#[utoipa::path(
    get,
    path = "/coverage/aligned",
    tag = "coverage",
    params(AlignedQuery),
    responses(
        (status = OK, description = "The blocks of the network `to` mined in the same time as the asked blocks of `chain`", body = AlignedResponse),
        (status = BAD_REQUEST, description = "The span is malformed", body = ErrorResponse),
        (status = NOT_FOUND, description = "A chain is not served here", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "The node did not answer", body = ErrorResponse),
    ),
)]
pub(crate) async fn aligned(
    State(state): State<AppState>,
    MaybeUser(user): MaybeUser,
    Query(query): Query<AlignedQuery>,
) -> Result<Json<AlignedResponse>, ApiError> {
    if query.from_block > query.to_block {
        return Err(ApiError::bad_request(
            "from_block must not be above to_block",
        ));
    }
    let near = chain(&state, query.chain.as_deref())?;
    let far = chain(&state, Some(&query.to))?;
    let personal = state.personal_rpc(user.as_ref()).await;
    personal
        .scope(async {
            let from_time = time_on(near, query.from_block).await?;
            let to_time = time_on(near, query.to_block).await?;
            let span = blocks_between(far.rpc_source().as_ref(), from_time, to_time)
                .await
                .map_err(|error| ApiError::upstream(error.to_string()))?;
            Ok(Json(AlignedResponse {
                chain_id: far.meta().chain_id,
                from_block: span.from_block(),
                to_block: span.to_block(),
                from_time,
                to_time,
            }))
        })
        .await
}

#[derive(Serialize, ToSchema)]
pub struct HeadResponse {
    chain_id: u64,
    head: u64,
}

#[utoipa::path(
    get,
    path = "/head",
    tag = "coverage",
    params(ChainQuery),
    responses(
        (status = OK, description = "The newest block the chain's nodes report right now", body = HeadResponse),
        (status = NOT_FOUND, description = "The chain is not served here", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "No node told its head block", body = ErrorResponse),
    ),
)]
pub(crate) async fn head(
    State(state): State<AppState>,
    Query(query): Query<ChainQuery>,
) -> Result<Json<HeadResponse>, ApiError> {
    let chain = chain(&state, query.chain.as_deref())?;
    let head = chain
        .head_block()
        .await
        .ok_or_else(|| ApiError::upstream("no node told its head block"))?;
    Ok(Json(HeadResponse {
        chain_id: chain.meta().chain_id,
        head,
    }))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SpanQuery {
    from_block: Option<u64>,
    to_block: Option<u64>,
    chain: Option<String>,
}

impl SpanQuery {
    fn span(&self) -> Result<Option<BlockRange>, ApiError> {
        span_of(self.from_block, self.to_block)
    }
}

fn span_of(from_block: Option<u64>, to_block: Option<u64>) -> Result<Option<BlockRange>, ApiError> {
    match (from_block, to_block) {
        (None, None) => Ok(None),
        (Some(from), Some(to)) if from <= to => Ok(Some(BlockRange::new(from, to))),
        (Some(_), Some(_)) => Err(ApiError::bad_request(
            "from_block must not be above to_block",
        )),
        _ => Err(ApiError::bad_request("from_block and to_block go together")),
    }
}

#[utoipa::path(
    get,
    path = "/coverage",
    tag = "coverage",
    params(SpanQuery),
    responses(
        (status = OK, description = "What the index holds over the asked span", body = CoverageResponse),
        (status = BAD_REQUEST, description = "The span is malformed", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "Clickhouse did not answer", body = ErrorResponse),
    ),
)]
pub(crate) async fn coverage(
    State(state): State<AppState>,
    Query(query): Query<SpanQuery>,
) -> Result<Json<CoverageResponse>, ApiError> {
    let chain = chain(&state, query.chain.as_deref())?;
    let span = query.span()?.unwrap_or(BlockRange::new(0, u64::MAX));
    let coverage = chain
        .explorer()
        .coverage(span)
        .await
        .map_err(|error| ApiError::upstream(error.to_string()))?;

    let dataset = if chain.explorer().has_dataset() {
        Some(DatasetResponse::new(chain.explorer().dataset_until().await))
    } else {
        None
    };

    Ok(Json(CoverageResponse::new(
        &coverage,
        chain.meta().chain_id,
        chain.explorer().persistent(),
        chain.head_block().await,
        chain.explorer().limits(),
        dataset,
    )))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct HistogramQuery {
    from_block: Option<u64>,
    to_block: Option<u64>,
    buckets: Option<u32>,
    chain: Option<String>,
}

#[utoipa::path(
    get,
    path = "/coverage/histogram",
    tag = "coverage",
    params(HistogramQuery),
    responses(
        (status = OK, description = "Indexed blocks and tx counts per bucket", body = HistogramResponse),
        (status = BAD_REQUEST, description = "The span is malformed", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "Clickhouse did not answer", body = ErrorResponse),
    ),
)]
pub(crate) async fn histogram(
    State(state): State<AppState>,
    Query(query): Query<HistogramQuery>,
) -> Result<Json<HistogramResponse>, ApiError> {
    let chain = chain(&state, query.chain.as_deref())?;
    let span = match span_of(query.from_block, query.to_block)? {
        Some(span) => Some(span),
        None => indexed_span(chain).await?,
    };

    let Some(span) = span else {
        return Ok(Json(HistogramResponse::new(None, Vec::new())));
    };

    let buckets = query
        .buckets
        .unwrap_or(DEFAULT_BUCKETS)
        .clamp(1, MAX_BUCKETS);

    let histogram = chain
        .explorer()
        .histogram(span, buckets)
        .await
        .map_err(|error| ApiError::upstream(error.to_string()))?;

    Ok(Json(HistogramResponse::new(Some(span), histogram)))
}

async fn indexed_span(chain: &ChainState) -> Result<Option<BlockRange>, ApiError> {
    let coverage = chain
        .explorer()
        .coverage(BlockRange::new(0, u64::MAX))
        .await
        .map_err(|error| ApiError::upstream(error.to_string()))?;

    Ok(coverage
        .lowest_block()
        .zip(coverage.highest_block())
        .map(|(lowest, highest)| BlockRange::new(lowest, highest)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn histogram_query(query: &str) -> HistogramQuery {
        serde_urlencoded::from_str(query).expect("the query string is readable")
    }

    #[test]
    fn a_histogram_span_survives_the_query_string() {
        let query = histogram_query("from_block=25990217&to_block=25993415&buckets=6");

        assert_eq!(query.buckets, Some(6));
        assert_eq!(
            span_of(query.from_block, query.to_block)
                .unwrap()
                .map(|span| (span.from_block(), span.to_block())),
            Some((25_990_217, 25_993_415))
        );
    }

    #[test]
    fn a_bare_histogram_query_leaves_the_span_open() {
        let query = histogram_query("buckets=120");

        assert!(span_of(query.from_block, query.to_block).unwrap().is_none());
    }

    #[test]
    fn a_coverage_span_survives_the_query_string() {
        let query: SpanQuery =
            serde_urlencoded::from_str("from_block=10&to_block=20").expect("readable");

        assert_eq!(
            query.span().unwrap().map(|span| span.block_count()),
            Some(11)
        );
    }

    #[test]
    fn half_a_span_is_turned_away() {
        assert!(span_of(Some(10), None).is_err());
        assert!(span_of(Some(20), Some(10)).is_err());
    }
}

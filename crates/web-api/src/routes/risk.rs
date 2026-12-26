use std::collections::HashMap;

use alloy_primitives::TxHash;
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use futures::StreamExt;

use application::{
    eth::{
        crossings::{self, Crossing, Peer},
        marks::Marker,
        ports::EthRpcSource,
    },
    risk::{NewRuleSet, NewWatch},
};
use domain::{
    account::{CaseId, TeamId},
    registry::WatchId,
};

use crate::{
    auth::{CurrentUser, MaybeActor, MaybeUser, accounts},
    dto::{
        account::parse_id,
        registry::display_address,
        risk::{
            AddWatchesRequest, AddedWatchesResponse, AddressMarksResponse, CrossingResponse,
            CrossingSideResponse, CrossingStatus, CrossingsQuery, FeedResponse, RiskLookupRequest,
            RuleSetResponse, SaveRuleSetRequest, WatchEventResponse, WatchResponse, marks_response,
        },
    },
    risk,
    routes::{ApiError, ErrorResponse, chain, registry::parse_addresses},
    state::AppState,
};

const MAX_CROSSINGS: usize = 8;
const RECEIPTS_AT_ONCE: usize = 4;
const SHOWN_EVENTS: usize = 200;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/risk/lookup", post(lookup))
        .route("/risk/feeds", get(feeds))
        .route("/risk/rule-sets", get(rule_sets).post(save_rule_set))
        .route("/teams/{team_id}/risk-rules", post(save_team_rule_set))
        .route("/bridges/crossings", get(crossings))
        .route("/watches", get(watches).post(add_watches))
        .route("/watches/events", get(watch_events))
        .route("/watches/{watch_id}", delete(remove_watch))
        .route(
            "/cases/{case_id}/watches",
            get(case_watches).post(add_case_watches),
        )
        .route("/cases/{case_id}/watches/events", get(case_watch_events))
        .route(
            "/cases/{case_id}/watches/{watch_id}",
            delete(remove_case_watch),
        )
}

#[utoipa::path(
    post,
    path = "/risk/lookup",
    tag = "risk",
    request_body = RiskLookupRequest,
    responses(
        (status = OK, description = "What is known against the addresses: OFAC listings, issuer freezes with their dates, labels, bridges and, when signed in, registry entities. An address without marks is left out", body = Vec<AddressMarksResponse>),
        (status = BAD_REQUEST, description = "Too many addresses or a broken one", body = ErrorResponse),
    ),
)]
pub(crate) async fn lookup(
    State(state): State<AppState>,
    MaybeActor(actor): MaybeActor,
    Json(request): Json<RiskLookupRequest>,
) -> Result<Json<Vec<AddressMarksResponse>>, ApiError> {
    let chain_id = request.chain.resolve(&state)?;
    let addresses = parse_addresses(&request.addresses)?;
    let marks = risk::markers(&state, chain_id, actor.as_ref())
        .await?
        .marks(&addresses)
        .await
        .map_err(application::account::AccountError::from)?;
    Ok(Json(marks_response(&marks, |address| {
        display_address(chain_id, address)
    })))
}

#[utoipa::path(
    get,
    path = "/risk/feeds",
    tag = "risk",
    responses(
        (status = OK, description = "The risk lists the server keeps, their edition and when they were last read", body = Vec<FeedResponse>),
        (status = SERVICE_UNAVAILABLE, description = "Accounts are off", body = ErrorResponse),
    ),
)]
pub(crate) async fn feeds(
    State(state): State<AppState>,
) -> Result<Json<Vec<FeedResponse>>, ApiError> {
    let feeds = accounts(&state)?
        .risk
        .listings
        .feeds()
        .await
        .map_err(application::account::AccountError::from)?;
    Ok(Json(feeds.iter().map(FeedResponse::from).collect()))
}

#[utoipa::path(
    get,
    path = "/risk/rule-sets",
    tag = "risk",
    responses(
        (status = OK, description = "The built-in rules and the newest version of every rule set of yours and your teams", body = Vec<RuleSetResponse>),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
    ),
)]
pub(crate) async fn rule_sets(
    State(state): State<AppState>,
    current: CurrentUser,
) -> Result<Json<Vec<RuleSetResponse>>, ApiError> {
    let stored = accounts(&state)?.risk.rules.list(&current.actor).await?;
    Ok(Json(
        std::iter::once(RuleSetResponse::standard())
            .chain(stored.iter().map(RuleSetResponse::from))
            .collect(),
    ))
}

async fn save(
    state: &AppState,
    current: &CurrentUser,
    team: Option<TeamId>,
    request: SaveRuleSetRequest,
) -> Result<(StatusCode, Json<RuleSetResponse>), ApiError> {
    let stored = accounts(state)?
        .risk
        .rules
        .save(
            &current.actor,
            NewRuleSet {
                team,
                name: request.name,
                rules: request.rules.into_iter().map(Into::into).collect(),
            },
        )
        .await?;
    Ok((StatusCode::CREATED, Json((&stored).into())))
}

#[utoipa::path(
    post,
    path = "/risk/rule-sets",
    tag = "risk",
    request_body = SaveRuleSetRequest,
    responses(
        (status = CREATED, description = "A new version of your own rule set, older versions stay as they were", body = RuleSetResponse),
        (status = BAD_REQUEST, description = "A rule is malformed", body = ErrorResponse),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
    ),
)]
pub(crate) async fn save_rule_set(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<SaveRuleSetRequest>,
) -> Result<(StatusCode, Json<RuleSetResponse>), ApiError> {
    save(&state, &current, None, request).await
}

#[utoipa::path(
    post,
    path = "/teams/{team_id}/risk-rules",
    tag = "risk",
    params(("team_id" = String, Path, description = "Team id")),
    request_body = SaveRuleSetRequest,
    responses(
        (status = CREATED, description = "A new version of a rule set of the team, older versions stay as they were", body = RuleSetResponse),
        (status = BAD_REQUEST, description = "A rule is malformed", body = ErrorResponse),
        (status = FORBIDDEN, description = "Your role is too low", body = ErrorResponse),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
    ),
)]
pub(crate) async fn save_team_rule_set(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(team_id): Path<String>,
    Json(request): Json<SaveRuleSetRequest>,
) -> Result<(StatusCode, Json<RuleSetResponse>), ApiError> {
    let team: TeamId = parse_id(&team_id, "team")?;
    save(&state, &current, Some(team), request).await
}

#[utoipa::path(
    get,
    path = "/bridges/crossings",
    tag = "risk",
    params(CrossingsQuery),
    responses(
        (status = OK, description = "The bridge crossings a transaction holds and their other side, matched only by the order or message id both chains carry. Reads LayerZero OFT and deBridge DLN", body = Vec<CrossingResponse>),
        (status = BAD_REQUEST, description = "The hash is malformed", body = ErrorResponse),
        (status = NOT_FOUND, description = "The chain is not served here or the node does not know the transaction", body = ErrorResponse),
        (status = BAD_GATEWAY, description = "The node did not answer", body = ErrorResponse),
    ),
)]
pub(crate) async fn crossings(
    State(state): State<AppState>,
    MaybeUser(user): MaybeUser,
    Query(query): Query<CrossingsQuery>,
) -> Result<Json<Vec<CrossingResponse>>, ApiError> {
    let personal = state.personal_rpc(user.as_ref()).await;
    personal.scope(cross(&state, query)).await
}

async fn cross(
    state: &AppState,
    query: CrossingsQuery,
) -> Result<Json<Vec<CrossingResponse>>, ApiError> {
    let here = chain(state, query.chain.as_deref())?;
    let raw = query.tx_hash.trim();
    let hash: TxHash = raw
        .parse()
        .map_err(|_| ApiError::bad_request(format!("{raw} is not a transaction hash")))?;
    let receipt = here
        .rpc()
        .receipt(&hash)
        .await
        .map_err(|error| ApiError::upstream(error.to_string()))?
        .ok_or_else(|| ApiError::not_found("the node does not know this transaction"))?;
    let chain_id = here.meta().chain_id;
    let mut answers = Vec::new();
    for crossing in crossings::read(&receipt).into_iter().take(MAX_CROSSINGS) {
        let side = CrossingSideResponse::new(chain_id, hash.to_string(), &crossing);
        let (status, there) = other_side(state, &crossing, query.timestamp).await;
        answers.push(CrossingResponse::new(side, &crossing, status, there));
    }
    Ok(Json(answers))
}

async fn other_side(
    state: &AppState,
    crossing: &Crossing,
    at: u64,
) -> (CrossingStatus, Option<CrossingSideResponse>) {
    let Some(Peer::Chain(peer)) = crossing.peer else {
        return (CrossingStatus::ChainNotServed, None);
    };
    let Some(there) = state.chain(Some(&peer.to_string())) else {
        return (CrossingStatus::ChainNotServed, None);
    };
    let Some(finder) = there.crossings() else {
        return (CrossingStatus::ChainNotServed, None);
    };
    let hunt = crossing.hunt(at);
    let candidates = match finder.candidates(&hunt).await {
        Ok(candidates) => candidates,
        Err(error) => {
            tracing::warn!("chain {peer}: could not look for a bridge crossing: {error}");
            return (CrossingStatus::Failed, None);
        }
    };
    let rpc: &dyn EthRpcSource = there.rpc();
    let mut receipts = futures::stream::iter(candidates)
        .map(|hash| async move { (hash, rpc.receipt(&hash).await) })
        .buffered(RECEIPTS_AT_ONCE);
    let mut failed = false;
    while let Some((hash, receipt)) = receipts.next().await {
        match receipt {
            Ok(Some(receipt)) => {
                let found = crossings::read(&receipt).into_iter().find(|found| {
                    found.protocol == crossing.protocol
                        && found.id == crossing.id
                        && found.side == hunt.side
                });
                if let Some(found) = found {
                    return (
                        CrossingStatus::Linked,
                        Some(CrossingSideResponse::new(peer, hash.to_string(), &found)),
                    );
                }
            }
            Ok(None) => {}
            Err(error) => {
                tracing::warn!("chain {peer}: no receipt of a crossing candidate: {error}");
                failed = true;
            }
        }
    }
    if failed {
        (CrossingStatus::Failed, None)
    } else {
        (CrossingStatus::NotFound, None)
    }
}

async fn list(
    state: &AppState,
    current: &CurrentUser,
    case: Option<CaseId>,
) -> Result<Json<Vec<WatchResponse>>, ApiError> {
    let accounts = accounts(state)?;
    let watches = accounts
        .risk
        .watches
        .list(&accounts.cases, &current.actor, case)
        .await?;
    Ok(Json(watches.iter().map(WatchResponse::from).collect()))
}

async fn add(
    state: &AppState,
    current: &CurrentUser,
    case: Option<CaseId>,
    request: AddWatchesRequest,
) -> Result<Json<AddedWatchesResponse>, ApiError> {
    let chain_id = request.chain.resolve(state)?;
    let addresses = parse_addresses(&request.addresses)?;
    let accounts = accounts(state)?;
    let shown = addresses
        .iter()
        .map(|address| display_address(chain_id, address))
        .collect();
    let added = accounts
        .risk
        .watches
        .add(
            &accounts.cases,
            &current.actor,
            NewWatch {
                case,
                chain_id,
                addresses,
                note: request.note,
            },
        )
        .await?;
    Ok(Json(AddedWatchesResponse {
        added,
        addresses: shown,
    }))
}

async fn remove(
    state: &AppState,
    current: &CurrentUser,
    case: Option<CaseId>,
    raw: &str,
) -> Result<StatusCode, ApiError> {
    let id: WatchId = parse_id(raw, "watch")?;
    let accounts = accounts(state)?;
    accounts
        .risk
        .watches
        .remove(&accounts.cases, &current.actor, case, id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn events(
    state: &AppState,
    current: &CurrentUser,
    case: Option<CaseId>,
) -> Result<Json<Vec<WatchEventResponse>>, ApiError> {
    let accounts = accounts(state)?;
    let service = &accounts.risk.watches;
    let chains: HashMap<WatchId, u64> = service
        .list(&accounts.cases, &current.actor, case)
        .await?
        .into_iter()
        .map(|watch| (watch.id, watch.chain_id))
        .collect();
    let events = service
        .events(&accounts.cases, &current.actor, case, SHOWN_EVENTS)
        .await?;
    Ok(Json(
        events
            .iter()
            .filter_map(|event| {
                let chain_id = chains.get(&event.watch)?;
                Some(WatchEventResponse::new(event, *chain_id))
            })
            .collect(),
    ))
}

#[utoipa::path(
    get,
    path = "/watches",
    tag = "risk",
    responses(
        (status = OK, description = "The addresses you watch for yourself", body = Vec<WatchResponse>),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
    ),
)]
pub(crate) async fn watches(
    State(state): State<AppState>,
    current: CurrentUser,
) -> Result<Json<Vec<WatchResponse>>, ApiError> {
    list(&state, &current, None).await
}

#[utoipa::path(
    post,
    path = "/watches",
    tag = "risk",
    request_body = AddWatchesRequest,
    responses(
        (status = OK, description = "How many addresses were not watched before", body = AddedWatchesResponse),
        (status = BAD_REQUEST, description = "Too many addresses or a broken one", body = ErrorResponse),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
    ),
)]
pub(crate) async fn add_watches(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<AddWatchesRequest>,
) -> Result<Json<AddedWatchesResponse>, ApiError> {
    add(&state, &current, None, request).await
}

#[utoipa::path(
    delete,
    path = "/watches/{watch_id}",
    tag = "risk",
    params(("watch_id" = String, Path, description = "Watch id")),
    responses(
        (status = NO_CONTENT, description = "The address is not watched any more, its events are gone"),
        (status = NOT_FOUND, description = "No such watch of yours", body = ErrorResponse),
    ),
)]
pub(crate) async fn remove_watch(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(watch_id): Path<String>,
) -> Result<StatusCode, ApiError> {
    remove(&state, &current, None, &watch_id).await
}

#[utoipa::path(
    get,
    path = "/watches/events",
    tag = "risk",
    responses(
        (status = OK, description = "What happened to the addresses you watch, newest first", body = Vec<WatchEventResponse>),
        (status = UNAUTHORIZED, description = "Not signed in", body = ErrorResponse),
    ),
)]
pub(crate) async fn watch_events(
    State(state): State<AppState>,
    current: CurrentUser,
) -> Result<Json<Vec<WatchEventResponse>>, ApiError> {
    events(&state, &current, None).await
}

#[utoipa::path(
    get,
    path = "/cases/{case_id}/watches",
    tag = "risk",
    params(("case_id" = String, Path, description = "Case id")),
    responses(
        (status = OK, description = "The addresses the case watches", body = Vec<WatchResponse>),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
    ),
)]
pub(crate) async fn case_watches(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(case_id): Path<String>,
) -> Result<Json<Vec<WatchResponse>>, ApiError> {
    list(&state, &current, Some(parse_id(&case_id, "case")?)).await
}

#[utoipa::path(
    post,
    path = "/cases/{case_id}/watches",
    tag = "risk",
    params(("case_id" = String, Path, description = "Case id")),
    request_body = AddWatchesRequest,
    responses(
        (status = OK, description = "How many addresses the case did not watch before", body = AddedWatchesResponse),
        (status = BAD_REQUEST, description = "Too many addresses or a broken one", body = ErrorResponse),
        (status = FORBIDDEN, description = "Your role is too low", body = ErrorResponse),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
    ),
)]
pub(crate) async fn add_case_watches(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(case_id): Path<String>,
    Json(request): Json<AddWatchesRequest>,
) -> Result<Json<AddedWatchesResponse>, ApiError> {
    add(&state, &current, Some(parse_id(&case_id, "case")?), request).await
}

#[utoipa::path(
    delete,
    path = "/cases/{case_id}/watches/{watch_id}",
    tag = "risk",
    params(
        ("case_id" = String, Path, description = "Case id"),
        ("watch_id" = String, Path, description = "Watch id"),
    ),
    responses(
        (status = NO_CONTENT, description = "The case does not watch the address any more, its events are gone"),
        (status = FORBIDDEN, description = "Your role is too low", body = ErrorResponse),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
    ),
)]
pub(crate) async fn remove_case_watch(
    State(state): State<AppState>,
    current: CurrentUser,
    Path((case_id, watch_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    remove(
        &state,
        &current,
        Some(parse_id(&case_id, "case")?),
        &watch_id,
    )
    .await
}

#[utoipa::path(
    get,
    path = "/cases/{case_id}/watches/events",
    tag = "risk",
    params(("case_id" = String, Path, description = "Case id")),
    responses(
        (status = OK, description = "What happened to the addresses the case watches, newest first", body = Vec<WatchEventResponse>),
        (status = NOT_FOUND, description = "Nothing here is visible to you", body = ErrorResponse),
    ),
)]
pub(crate) async fn case_watch_events(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(case_id): Path<String>,
) -> Result<Json<Vec<WatchEventResponse>>, ApiError> {
    events(&state, &current, Some(parse_id(&case_id, "case")?)).await
}

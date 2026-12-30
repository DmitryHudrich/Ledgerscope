use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post},
};

use application::registry::{
    AddressItem, EntityFilter, EntityPatch, NewEntity, NewFact, NewRelation, ScopeInput,
};
use domain::registry::{CategorySlug, EntityId, EntityKind, FactId, RelationId};

use crate::{
    auth::{CurrentUser, accounts},
    dto::{
        account::{parse_id, team_ids},
        parse_address_on,
        registry::{
            AddEntityAddressesRequest, AddExchangeAddressesRequest, AddressBatchResponse,
            AttributionPage, ChainQuery, ClusterResponse, CreateEntityRequest, CreateFactRequest,
            CreateRelationRequest, CreatedEntityResponse, EntitiesQuery, EntityAddressRequest,
            EntityDetailResponse, EntityPage, EntityResponse, ExchangeAddressesResponse,
            FactResponse, PageQuery, RelationResponse, UpdateEntityRequest, address_provenance,
            parse_time, resolve_chain,
        },
    },
    routes::{ApiError, ErrorResponse},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/entities", get(entities).post(create_entity))
        .route("/entities/exchange-addresses", post(add_exchange_addresses))
        .route("/entities/{entity_id}", get(entity).patch(update_entity))
        .route("/entities/{entity_id}/clusters", get(entity_clusters))
        .route("/entities/{entity_id}/addresses", post(add_addresses))
        .route(
            "/entities/{entity_id}/attributions",
            get(entity_attributions),
        )
        .route("/entities/{entity_id}/facts", post(add_fact))
        .route("/entities/{entity_id}/facts/{fact_id}", delete(retire_fact))
        .route("/entities/{entity_id}/relations", post(add_relation))
        .route(
            "/entities/{entity_id}/relations/{relation_id}",
            delete(retire_relation),
        )
}

fn address_items(
    state: &AppState,
    requests: &[EntityAddressRequest],
) -> Result<Vec<AddressItem>, ApiError> {
    if requests.len() > application::registry::MAX_BATCH {
        return Err(ApiError::bad_request(format!(
            "at most {} addresses at a time",
            application::registry::MAX_BATCH
        )));
    }
    requests
        .iter()
        .map(|request| {
            let chain_id = request.chain.resolve(state)?;
            Ok(AddressItem {
                chain_id,
                address: parse_address_on(chain_id, &request.address)
                    .map_err(ApiError::bad_request)?,
                role: request.role,
            })
        })
        .collect()
}

#[utoipa::path(
    get,
    path = "/entities",
    tag = "entities",
    params(EntitiesQuery),
    responses((status = OK, description = "Entities by name or alias, category (with subcategories) and kind, newest first", body = EntityPage)),
)]
pub(crate) async fn entities(
    State(state): State<AppState>,
    current: CurrentUser,
    Query(query): Query<EntitiesQuery>,
) -> Result<Json<EntityPage>, ApiError> {
    let category = query
        .category
        .as_deref()
        .filter(|raw| !raw.trim().is_empty())
        .map(CategorySlug::parse)
        .transpose()
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    let kind = query
        .kind
        .as_deref()
        .filter(|raw| !raw.trim().is_empty())
        .map(str::parse::<EntityKind>)
        .transpose()
        .map_err(ApiError::bad_request)?;
    let page = PageQuery {
        limit: query.limit,
        cursor: query.cursor,
    }
    .page()?;
    let paged = accounts(&state)?
        .registry
        .entities
        .list(
            &current.actor,
            EntityFilter {
                search: query.search,
                category,
                kind,
            },
            page,
        )
        .await?;
    Ok(Json(EntityPage::new(&paged)))
}

#[utoipa::path(
    post,
    path = "/entities",
    tag = "entities",
    request_body = CreateEntityRequest,
    responses(
        (status = CREATED, description = "The new entity, with or without addresses; given addresses are attributed to it in its own scope, each with its own outcome", body = CreatedEntityResponse),
        (status = BAD_REQUEST, description = "A broken field or address, or more than 1000 addresses", body = ErrorResponse),
        (status = FORBIDDEN, description = "Only curators write the global registry, only canvas editors write a canvas", body = ErrorResponse),
    ),
)]
pub(crate) async fn create_entity(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<CreateEntityRequest>,
) -> Result<(StatusCode, Json<CreatedEntityResponse>), ApiError> {
    let items = address_items(&state, &request.addresses)?;
    let provenance = address_provenance(request.provenance);
    let new = NewEntity {
        scope: request.scope.input()?,
        kind: request.kind,
        name: request.name,
        aliases: request.aliases,
        parent: request
            .parent_id
            .as_deref()
            .map(|raw| parse_id::<EntityId>(raw, "entity"))
            .transpose()?,
        categories: request.categories,
        jurisdiction: request.jurisdiction,
        website: request.website,
        description: request.description,
        risk_override: request.risk_override,
        share_with: team_ids(&request.share_with)?,
    };
    let registry = &accounts(&state)?.registry;
    let entity = registry.entities.create(&current.actor, new).await?;
    let outcome = if items.is_empty() {
        Vec::new()
    } else {
        registry
            .attributions
            .attribute_many(
                &current.actor,
                &ScopeInput::of(entity.scope),
                entity.id,
                items,
                &provenance,
            )
            .await?
    };
    Ok((
        StatusCode::CREATED,
        Json(CreatedEntityResponse {
            entity: (&entity).into(),
            addresses: AddressBatchResponse::new(outcome),
        }),
    ))
}

#[utoipa::path(
    post,
    path = "/entities/{entity_id}/addresses",
    tag = "entities",
    params(("entity_id" = String, Path, description = "Entity id")),
    request_body = AddEntityAddressesRequest,
    responses(
        (status = OK, description = "Addresses attributed to the entity, in the given scope or the entity's own; ones it already holds are reported, not doubled", body = AddressBatchResponse),
        (status = BAD_REQUEST, description = "A broken address or more than 1000 of them", body = ErrorResponse),
        (status = NOT_FOUND, description = "No such entity among visible ones", body = ErrorResponse),
    ),
)]
pub(crate) async fn add_addresses(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
    Json(request): Json<AddEntityAddressesRequest>,
) -> Result<Json<AddressBatchResponse>, ApiError> {
    let id: EntityId = parse_id(&raw, "entity")?;
    let items = address_items(&state, &request.addresses)?;
    let provenance = address_provenance(request.provenance);
    let registry = &accounts(&state)?.registry;
    let scope = match request.scope {
        Some(scope) => scope.input()?,
        None => {
            let detail = registry.entities.get(&current.actor, id).await?;
            ScopeInput::of(detail.entity.scope)
        }
    };
    let outcome = registry
        .attributions
        .attribute_many(&current.actor, &scope, id, items, &provenance)
        .await?;
    Ok(Json(AddressBatchResponse::new(outcome)))
}

#[utoipa::path(
    post,
    path = "/entities/exchange-addresses",
    tag = "entities",
    request_body = AddExchangeAddressesRequest,
    responses(
        (status = OK, description = "Known addresses of an exchange, found by name or alias or created with the exchange category. Every address needs a chain, a role and a source: a link or how it is known, for the whole list or per row. Each row answers in the same order: added, already, conflict with the entity that holds it, repeated, wrong_address for the chain, or failed", body = ExchangeAddressesResponse),
        (status = BAD_REQUEST, description = "No source or role, no addresses or more than 1000 of them", body = ErrorResponse),
        (status = FORBIDDEN, description = "Only curators write the global registry, only canvas editors write a canvas", body = ErrorResponse),
        (status = CONFLICT, description = "An entity with this name exists but is not an exchange", body = ErrorResponse),
    ),
)]
pub(crate) async fn add_exchange_addresses(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<AddExchangeAddressesRequest>,
) -> Result<Json<ExchangeAddressesResponse>, ApiError> {
    let import = request.import(&state)?;
    let imported = accounts(&state)?
        .registry
        .exchanges
        .import(&current.actor, import)
        .await?;
    Ok(Json(imported.into()))
}

#[utoipa::path(
    get,
    path = "/entities/{entity_id}",
    tag = "entities",
    params(("entity_id" = String, Path, description = "Entity id")),
    responses(
        (status = OK, description = "The entity with sub-entities, categories, identity facts and relations", body = EntityDetailResponse),
        (status = NOT_FOUND, description = "No such entity among visible ones", body = ErrorResponse),
    ),
)]
pub(crate) async fn entity(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
) -> Result<Json<EntityDetailResponse>, ApiError> {
    let id: EntityId = parse_id(&raw, "entity")?;
    let detail = accounts(&state)?
        .registry
        .entities
        .get(&current.actor, id)
        .await?;
    Ok(Json((&detail).into()))
}

#[utoipa::path(
    patch,
    path = "/entities/{entity_id}",
    tag = "entities",
    params(("entity_id" = String, Path, description = "Entity id")),
    request_body = UpdateEntityRequest,
    responses((status = OK, description = "The changed entity", body = EntityResponse)),
)]
pub(crate) async fn update_entity(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
    Json(request): Json<UpdateEntityRequest>,
) -> Result<Json<EntityResponse>, ApiError> {
    let id: EntityId = parse_id(&raw, "entity")?;
    let parent = match request.parent_id {
        Some(Some(raw)) => Some(Some(parse_id::<EntityId>(&raw, "entity")?)),
        Some(None) => Some(None),
        None => None,
    };
    let patch = EntityPatch {
        kind: request.kind,
        name: request.name,
        aliases: request.aliases,
        parent,
        categories: request.categories,
        jurisdiction: request.jurisdiction,
        website: request.website,
        description: request.description,
        risk_override: request.risk_override,
        share_with: request.share_with.as_deref().map(team_ids).transpose()?,
    };
    let entity = accounts(&state)?
        .registry
        .entities
        .update(&current.actor, id, patch)
        .await?;
    Ok(Json((&entity).into()))
}

#[utoipa::path(
    get,
    path = "/entities/{entity_id}/clusters",
    tag = "entities",
    params(("entity_id" = String, Path, description = "Entity id"), ChainQuery),
    responses((status = OK, description = "Live clusters attributed to the entity, biggest first", body = Vec<ClusterResponse>)),
)]
pub(crate) async fn entity_clusters(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
    Query(query): Query<ChainQuery>,
) -> Result<Json<Vec<ClusterResponse>>, ApiError> {
    let id: EntityId = parse_id(&raw, "entity")?;
    let chain = query
        .chain
        .as_deref()
        .filter(|raw| !raw.trim().is_empty())
        .map(|raw| resolve_chain(&state, raw))
        .transpose()?;
    let clusters = accounts(&state)?
        .registry
        .entities
        .clusters(&current.actor, id, chain)
        .await?;
    Ok(Json(clusters.iter().map(ClusterResponse::from).collect()))
}

#[utoipa::path(
    get,
    path = "/entities/{entity_id}/attributions",
    tag = "entities",
    params(("entity_id" = String, Path, description = "Entity id"), PageQuery),
    responses((status = OK, description = "Live attributions to the entity, newest first", body = AttributionPage)),
)]
pub(crate) async fn entity_attributions(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
    Query(page): Query<PageQuery>,
) -> Result<Json<AttributionPage>, ApiError> {
    let id: EntityId = parse_id(&raw, "entity")?;
    let paged = accounts(&state)?
        .registry
        .entities
        .attributions(&current.actor, id, page.page()?)
        .await?;
    Ok(Json(AttributionPage::new(&paged)))
}

#[utoipa::path(
    post,
    path = "/entities/{entity_id}/facts",
    tag = "identity",
    params(("entity_id" = String, Path, description = "Entity id")),
    request_body = CreateFactRequest,
    responses(
        (status = CREATED, description = "The fact with its provenance", body = FactResponse),
        (status = CONFLICT, description = "The entity already holds it, or the field takes one value", body = ErrorResponse),
    ),
)]
pub(crate) async fn add_fact(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
    Json(request): Json<CreateFactRequest>,
) -> Result<(StatusCode, Json<FactResponse>), ApiError> {
    let new = NewFact {
        entity_id: parse_id(&raw, "entity")?,
        field: request.field,
        value: request.value,
        provenance: request.provenance.into(),
        observed_at: parse_time(request.observed_at.as_deref(), "observed_at")?,
    };
    let fact = accounts(&state)?
        .registry
        .identity
        .add_fact(&current.actor, &request.scope.input()?, new)
        .await?;
    Ok((StatusCode::CREATED, Json((&fact).into())))
}

#[utoipa::path(
    delete,
    path = "/entities/{entity_id}/facts/{fact_id}",
    tag = "identity",
    params(
        ("entity_id" = String, Path, description = "Entity id"),
        ("fact_id" = String, Path, description = "Fact id"),
    ),
    responses((status = NO_CONTENT, description = "The fact is retired, it stays in storage")),
)]
pub(crate) async fn retire_fact(
    State(state): State<AppState>,
    current: CurrentUser,
    Path((entity, fact)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let entity: EntityId = parse_id(&entity, "entity")?;
    let fact: FactId = parse_id(&fact, "fact")?;
    accounts(&state)?
        .registry
        .identity
        .retire_fact(&current.actor, entity, fact)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/entities/{entity_id}/relations",
    tag = "identity",
    params(("entity_id" = String, Path, description = "Entity the relation starts from")),
    request_body = CreateRelationRequest,
    responses((status = CREATED, description = "The relation", body = RelationResponse)),
)]
pub(crate) async fn add_relation(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
    Json(request): Json<CreateRelationRequest>,
) -> Result<(StatusCode, Json<RelationResponse>), ApiError> {
    let new = NewRelation {
        from_entity: parse_id(&raw, "entity")?,
        to_entity: parse_id(&request.to_entity_id, "entity")?,
        kind: request.kind,
        provenance: request.provenance.into(),
        facts: request
            .fact_ids
            .iter()
            .map(|raw| parse_id(raw, "fact"))
            .collect::<Result<_, _>>()?,
        valid_from: parse_time(request.valid_from.as_deref(), "valid_from")?,
        valid_to: parse_time(request.valid_to.as_deref(), "valid_to")?,
    };
    let relation = accounts(&state)?
        .registry
        .identity
        .add_relation(&current.actor, &request.scope.input()?, new)
        .await?;
    Ok((StatusCode::CREATED, Json((&relation).into())))
}

#[utoipa::path(
    delete,
    path = "/entities/{entity_id}/relations/{relation_id}",
    tag = "identity",
    params(
        ("entity_id" = String, Path, description = "Entity id"),
        ("relation_id" = String, Path, description = "Relation id"),
    ),
    responses((status = NO_CONTENT, description = "The relation is retired, it stays in storage")),
)]
pub(crate) async fn retire_relation(
    State(state): State<AppState>,
    current: CurrentUser,
    Path((entity, relation)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let entity: EntityId = parse_id(&entity, "entity")?;
    let relation: RelationId = parse_id(&relation, "relation")?;
    accounts(&state)?
        .registry
        .identity
        .retire_relation(&current.actor, entity, relation)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

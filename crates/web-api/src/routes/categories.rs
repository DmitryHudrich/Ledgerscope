use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, patch},
};

use application::registry::{CategoryPatch, NewCategory};
use domain::registry::CategoryId;

use crate::{
    auth::{CurrentUser, accounts},
    dto::{
        account::parse_id,
        registry::{CategoryResponse, CreateCategoryRequest, UpdateCategoryRequest},
    },
    routes::{ApiError, ErrorResponse},
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/categories", get(categories).post(create_category))
        .route(
            "/categories/{category_id}",
            patch(update_category).delete(delete_category),
        )
}

#[utoipa::path(
    get,
    path = "/categories",
    tag = "categories",
    responses((status = OK, description = "The category tree with default risks", body = Vec<CategoryResponse>)),
)]
pub(crate) async fn categories(
    State(state): State<AppState>,
    _current: CurrentUser,
) -> Result<Json<Vec<CategoryResponse>>, ApiError> {
    let categories = accounts(&state)?.registry.categories.list().await?;
    Ok(Json(CategoryResponse::tree(&categories)))
}

#[utoipa::path(
    post,
    path = "/categories",
    tag = "categories",
    request_body = CreateCategoryRequest,
    responses(
        (status = CREATED, description = "The new category", body = CategoryResponse),
        (status = FORBIDDEN, description = "Only curators change categories", body = ErrorResponse),
        (status = CONFLICT, description = "The slug is taken", body = ErrorResponse),
    ),
)]
pub(crate) async fn create_category(
    State(state): State<AppState>,
    current: CurrentUser,
    Json(request): Json<CreateCategoryRequest>,
) -> Result<(StatusCode, Json<CategoryResponse>), ApiError> {
    let new = NewCategory {
        slug: request.slug,
        name: request.name,
        parent: request
            .parent_id
            .as_deref()
            .map(|raw| parse_id::<CategoryId>(raw, "category"))
            .transpose()?,
        default_risk: request.default_risk,
    };
    let category = accounts(&state)?
        .registry
        .categories
        .create(&current.actor, new)
        .await?;
    Ok((StatusCode::CREATED, Json(CategoryResponse::flat(&category))))
}

#[utoipa::path(
    patch,
    path = "/categories/{category_id}",
    tag = "categories",
    params(("category_id" = String, Path, description = "Category id")),
    request_body = UpdateCategoryRequest,
    responses(
        (status = OK, description = "The changed category", body = CategoryResponse),
        (status = UNPROCESSABLE_ENTITY, description = "A slug never changes", body = ErrorResponse),
    ),
)]
pub(crate) async fn update_category(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
    Json(request): Json<UpdateCategoryRequest>,
) -> Result<Json<CategoryResponse>, ApiError> {
    let id: CategoryId = parse_id(&raw, "category")?;
    let parent = match request.parent_id {
        Some(Some(raw)) => Some(Some(parse_id::<CategoryId>(&raw, "category")?)),
        Some(None) => Some(None),
        None => None,
    };
    let category = accounts(&state)?
        .registry
        .categories
        .update(
            &current.actor,
            id,
            CategoryPatch {
                slug: request.slug,
                name: request.name,
                parent,
                default_risk: request.default_risk,
            },
        )
        .await?;
    Ok(Json(CategoryResponse::flat(&category)))
}

#[utoipa::path(
    delete,
    path = "/categories/{category_id}",
    tag = "categories",
    params(("category_id" = String, Path, description = "Category id")),
    responses(
        (status = NO_CONTENT, description = "The category is gone"),
        (status = CONFLICT, description = "Entities or child categories still use it", body = ErrorResponse),
    ),
)]
pub(crate) async fn delete_category(
    State(state): State<AppState>,
    current: CurrentUser,
    Path(raw): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id: CategoryId = parse_id(&raw, "category")?;
    accounts(&state)?
        .registry
        .categories
        .delete(&current.actor, id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

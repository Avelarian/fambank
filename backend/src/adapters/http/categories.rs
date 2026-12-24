//! Inbound HTTP adapter for category management (spec 002, ticket T3):
//!
//! - `GET /categories` — list all categories, predefined + custom, returns
//!   200 + a JSON array (401 without a valid `Authorization: Bearer` JWT),
//! - `POST /categories` — create a custom category, returns 201 + the created
//!   category (409 on a duplicate name, 400 on an invalid payload, 401
//!   without a valid bearer JWT),
//! - `PUT /categories/{id}` — rename a category, returns 200 + the renamed
//!   category (transactions referencing it automatically show the new name
//!   via the foreign key; 404 on an unknown id, 409 on a duplicate name, 400
//!   on a malformed id or payload, 401 without a valid bearer JWT),
//! - `DELETE /categories/{id}` — delete a category, returns 204 when
//!   unreferenced, 409 when transactions reference it, 404 on an unknown id,
//!   400 on a malformed id, 401 without a valid bearer JWT.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::application::category_service::{
    CategoryService, CategoryServiceError, CreateCategoryRequest, RenameCategoryRequest,
};
use crate::domain::category::Category;

use super::ErrorResponse;

/// State for the categories router.
#[derive(Clone)]
pub struct CategoriesState {
    service: Arc<CategoryService>,
}

/// Builds the categories router with the four category management endpoints.
pub fn categories_router(service: Arc<CategoryService>) -> Router {
    Router::new()
        .route("/categories", post(create_category).get(list_categories))
        .route(
            "/categories/{id}",
            put(rename_category).delete(delete_category),
        )
        .with_state(CategoriesState { service })
}

/// Body of `POST /categories`.
#[derive(Clone, Debug, Deserialize)]
pub struct CreateCategoryBody {
    /// The category name (non-empty, at most 64 chars).
    pub name: String,
    /// `income` or `expense`.
    #[serde(rename = "type")]
    pub category_type: String,
}

/// Body of `PUT /categories/{id}`.
#[derive(Clone, Debug, Deserialize)]
pub struct RenameCategoryBody {
    /// The new category name.
    pub name: String,
}

/// A category as returned by the category endpoints.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CategoryDto {
    /// The category id (UUID).
    pub id: String,
    /// The category name.
    pub name: String,
    /// `income` or `expense`.
    #[serde(rename = "type")]
    pub category_type: String,
    /// Whether the category was seeded by a migration (vs. user-defined).
    pub is_predefined: bool,
    /// Unix timestamp (seconds) of when the category was created.
    pub created_at: u64,
}

impl From<&Category> for CategoryDto {
    fn from(category: &Category) -> Self {
        Self {
            id: category.id().to_string(),
            name: category.name().as_str().to_string(),
            category_type: category.category_type().as_str().to_string(),
            is_predefined: category.is_predefined(),
            created_at: category.created_at(),
        }
    }
}

async fn list_categories(State(state): State<CategoriesState>, headers: HeaderMap) -> Response {
    // Authentication first: no valid bearer token -> 401.
    let Some(token) = bearer_token(&headers) else {
        return error_response(StatusCode::UNAUTHORIZED, "missing bearer token");
    };

    match state.service.list(&token).await {
        Ok(categories) => {
            let dtos: Vec<CategoryDto> = categories.iter().map(CategoryDto::from).collect();
            (StatusCode::OK, Json(dtos)).into_response()
        }
        Err(err) => service_error_response(err),
    }
}

async fn create_category(
    State(state): State<CategoriesState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // Authentication first: no valid bearer token -> 401 regardless of body.
    let Some(token) = bearer_token(&headers) else {
        return error_response(StatusCode::UNAUTHORIZED, "missing bearer token");
    };

    let request = match serde_json::from_slice::<CreateCategoryBody>(&body) {
        Ok(body) => CreateCategoryRequest::new(body.name, body.category_type),
        Err(err) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                format!("invalid request body: {err}"),
            );
        }
    };

    match state.service.create(&token, request).await {
        Ok(category) => (StatusCode::CREATED, Json(CategoryDto::from(&category))).into_response(),
        Err(err) => service_error_response(err),
    }
}

async fn rename_category(
    State(state): State<CategoriesState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    // Authentication first: no valid bearer token -> 401 regardless of body.
    let Some(token) = bearer_token(&headers) else {
        return error_response(StatusCode::UNAUTHORIZED, "missing bearer token");
    };

    let request = match serde_json::from_slice::<RenameCategoryBody>(&body) {
        Ok(body) => RenameCategoryRequest::new(body.name),
        Err(err) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                format!("invalid request body: {err}"),
            );
        }
    };

    match state.service.rename(&token, &id, request).await {
        Ok(category) => (StatusCode::OK, Json(CategoryDto::from(&category))).into_response(),
        Err(err) => service_error_response(err),
    }
}

async fn delete_category(
    State(state): State<CategoriesState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    // Authentication first: no valid bearer token -> 401.
    let Some(token) = bearer_token(&headers) else {
        return error_response(StatusCode::UNAUTHORIZED, "missing bearer token");
    };

    match state.service.delete(&token, &id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => service_error_response(err),
    }
}

/// Maps a [`CategoryServiceError`] onto an HTTP status + JSON error body.
fn service_error_response(err: CategoryServiceError) -> Response {
    let status = match &err {
        CategoryServiceError::Unauthorized => StatusCode::UNAUTHORIZED,
        CategoryServiceError::Validation(_) => StatusCode::BAD_REQUEST,
        CategoryServiceError::NotFound => StatusCode::NOT_FOUND,
        CategoryServiceError::DuplicateName => StatusCode::CONFLICT,
        CategoryServiceError::ReferencedByTransactions => StatusCode::CONFLICT,
        CategoryServiceError::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    error_response(status, err.to_string())
}

/// Extracts the token from an `Authorization: Bearer <token>` header.
fn bearer_token(headers: &HeaderMap) -> Option<String> {
    let value = headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?;
    let (scheme, token) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = token.trim();
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

/// Builds a JSON error response with the given status.
fn error_response(status: StatusCode, message: impl Into<String>) -> Response {
    (
        status,
        Json(ErrorResponse {
            error: message.into(),
        }),
    )
        .into_response()
}

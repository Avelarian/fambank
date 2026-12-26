//! Inbound HTTP adapter: exposes the auth gateway endpoints
//!
//! - `POST /auth/register` - create a user, returns 201 + JWT (409 on
//!   duplicate email, 400 on invalid input),
//! - `POST /auth/login` - verify credentials, returns 200 + JWT (401 on
//!   wrong credentials),
//!
//! the transaction endpoints
//!
//! - `POST /transactions` - create a transaction for the authenticated user
//!   (201, 401 without a valid bearer JWT, 400 on an invalid payload),
//! - `GET /transactions` - list the authenticated user's own transactions,
//!   newest first (200, 401 without a valid bearer JWT),
//! - `DELETE /transactions/{id}` - delete one of the authenticated user's
//!   own transactions (204, 404 on an unknown id, 400 on a malformed id,
//!   401 without a valid bearer JWT); the pre-computed monthly summaries
//!   are retracted atomically,
//!
//! the category management endpoints (spec 002, ticket T3)
//!
//! - `GET /categories` - list all categories, predefined + custom (200, 401
//!   without a valid bearer JWT),
//! - `POST /categories` - create a custom category (201, 409 on a duplicate
//!   name, 400 on an invalid payload, 401 without a valid bearer JWT),
//! - `PUT /categories/{id}` - rename a category; transactions referencing it
//!   automatically show the new name via the foreign key (200, 404 on an
//!   unknown id, 409 on a duplicate name, 401 without a valid bearer JWT),
//! - `DELETE /categories/{id}` - delete a category (204 when unreferenced, 409
//!   when transactions reference it, 404 on an unknown id, 401 without a
//!   valid bearer JWT),
//!
//! and the metrics endpoints (spec 002, ticket T4)
//!
//! - `GET /metrics/spending-by-category?month=YYYY-MM` - per-category totals
//!   for the month (200, 401 without a valid bearer JWT, 400 on a malformed
//!   month),
//! - `GET /metrics/savings-rate?month=YYYY-MM` - income, expenses, net
//!   savings and the savings rate in percent for the month (200, 401, 400),
//! - `GET /metrics/monthly-overview?month=YYYY-MM` - income, expenses, net
//!   and transaction count for the month (200, 401, 400),
//! - `GET /metrics/category-trends?category_id={id}&months={n}` - monthly
//!   totals for one category over the last n months (200, 400 on malformed
//!   parameters, 404 on an unknown category, 401 without a valid JWT).
//!
//! All metrics endpoints default `month` to the current month, read from
//! the pre-computed `monthly_summaries` table and scope data to the
//! authenticated user.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::application::auth_service::{
    AuthError, AuthService, AuthSession, LoginRequest, RegisterRequest,
};
use crate::application::category_service::CategoryService;
use crate::application::metrics_service::MetricsService;
use crate::application::transaction_service::TransactionService;

mod categories;
mod metrics;
mod transactions;

pub use categories::{
    categories_router, CategoriesState, CategoryDto, CreateCategoryBody, RenameCategoryBody,
};
pub use metrics::{
    metrics_router, CategorySpendingDto, CategoryTrendDto, MetricsState, MonthlyOverviewDto,
    SavingsRateDto,
};
pub use transactions::{transactions_router, CreateTransactionBody, TransactionDto};

/// Body of `POST /auth/register`.
#[derive(Clone, Debug, Deserialize)]
pub struct RegisterBody {
    /// The email address to register with.
    pub email: String,
    /// The plain-text password (min 8 chars).
    pub password: String,
}

/// Body of `POST /auth/login`.
#[derive(Clone, Debug, Deserialize)]
pub struct LoginBody {
    /// The email address to log in with.
    pub email: String,
    /// The plain-text password.
    pub password: String,
}

/// The authenticated user, as returned in an [`AuthResponse`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UserDto {
    /// The user id (UUID).
    pub id: String,
    /// The user's email.
    pub email: String,
}

/// Successful register/login response body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AuthResponse {
    /// The signed JWT.
    pub token: String,
    /// Always `"Bearer"`.
    pub token_type: String,
    /// Unix timestamp (seconds) at which the token expires.
    pub expires_at: u64,
    /// The authenticated user.
    pub user: UserDto,
}

impl From<AuthSession> for AuthResponse {
    fn from(session: AuthSession) -> Self {
        Self {
            token: session.token().to_string(),
            token_type: "Bearer".to_string(),
            expires_at: session.expires_at(),
            user: UserDto {
                id: session.user_id().to_string(),
                email: session.email().to_string(),
            },
        }
    }
}

/// Error response body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ErrorResponse {
    /// Human-readable error message.
    pub error: String,
}

/// Builds the auth router with the two auth endpoints.
pub fn auth_router(auth: Arc<AuthService>) -> Router {
    Router::new()
        .route("/auth/register", post(register))
        .route("/auth/login", post(login))
        .with_state(auth)
}

/// Builds the whole application router: auth endpoints, the transaction
/// endpoints, the category management endpoints and the metrics endpoints.
pub fn app_router(
    auth: Arc<AuthService>,
    transactions: Arc<TransactionService>,
    categories: Arc<CategoryService>,
    metrics: Arc<MetricsService>,
) -> Router {
    Router::new()
        .merge(auth_router(auth))
        .merge(transactions_router(transactions))
        .merge(categories_router(categories))
        .merge(metrics_router(metrics))
}

async fn register(
    State(auth): State<Arc<AuthService>>,
    Json(body): Json<RegisterBody>,
) -> Response {
    match auth
        .register(RegisterRequest::new(body.email, body.password))
        .await
    {
        Ok(session) => (StatusCode::CREATED, Json(AuthResponse::from(session))).into_response(),
        Err(err) => error_response(err),
    }
}

async fn login(State(auth): State<Arc<AuthService>>, Json(body): Json<LoginBody>) -> Response {
    match auth
        .login(LoginRequest::new(body.email, body.password))
        .await
    {
        Ok(session) => (StatusCode::OK, Json(AuthResponse::from(session))).into_response(),
        Err(err) => error_response(err),
    }
}

/// Maps an [`AuthError`] onto an HTTP status + JSON error body.
fn error_response(err: AuthError) -> Response {
    let status = match &err {
        AuthError::Validation(_) => StatusCode::BAD_REQUEST,
        AuthError::DuplicateEmail => StatusCode::CONFLICT,
        AuthError::InvalidCredentials => StatusCode::UNAUTHORIZED,
        AuthError::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (
        status,
        Json(ErrorResponse {
            error: err.to_string(),
        }),
    )
        .into_response()
}

//! Inbound HTTP adapter for transactions:
//!
//! - `POST /transactions` - create a transaction for the authenticated
//!   user, returns 201 + the created transaction (401 without a valid
//!   `Authorization: Bearer` JWT, 400 on an invalid payload),
//! - `GET /transactions` - list the authenticated user's own transactions,
//!   newest first, returns 200 + a JSON array (401 without a valid
//!   `Authorization: Bearer` JWT),
//! - `DELETE /transactions/{id}` - delete one of the authenticated user's
//!   own transactions, returns 204 (401 without a valid bearer JWT, 400 on
//!   a malformed id, 404 when no such transaction exists for this user).
//!   The pre-computed monthly summaries are retracted atomically.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::application::transaction_service::{
    CreateTransactionRequest, TransactionService, TransactionServiceError,
};
use crate::domain::transaction::TransactionWithCategory;

use super::ErrorResponse;

/// State for the transactions router.
#[derive(Clone)]
pub struct TransactionsState {
    service: Arc<TransactionService>,
}

/// Builds the transactions router with `POST /transactions`,
/// `GET /transactions` and `DELETE /transactions/{id}`.
pub fn transactions_router(service: Arc<TransactionService>) -> Router {
    Router::new()
        .route(
            "/transactions",
            post(create_transaction).get(list_transactions),
        )
        .route(
            "/transactions/{id}",
            axum::routing::delete(delete_transaction),
        )
        .with_state(TransactionsState { service })
}

/// Body of `POST /transactions`.
#[derive(Clone, Debug, Deserialize)]
pub struct CreateTransactionBody {
    /// The amount in major units (e.g. `12.34`); must be positive - the sign
    /// is derived from `type`.
    pub amount: f64,
    /// The id (UUID) of the category; optional, `null`/omitted means
    /// uncategorized. A malformed UUID is rejected with 400.
    #[serde(default)]
    pub category_id: Option<String>,
    /// A free-form note; optional, defaults to empty.
    #[serde(default)]
    pub note: String,
    /// The transaction date, ISO `YYYY-MM-DD`.
    pub date: String,
    /// `income` or `expense`.
    #[serde(rename = "type")]
    pub transaction_type: String,
}

/// The created transaction, as returned by `POST /transactions`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TransactionDto {
    /// The transaction id (UUID).
    pub id: String,
    /// The id of the owning user.
    pub user_id: String,
    /// The signed amount in decimal units, e.g. `"-12.34"`.
    pub amount: String,
    /// The signed amount in integer cents, e.g. `-1234`.
    pub amount_cents: i64,
    /// The id (UUID) of the category, or `null` when uncategorized.
    pub category_id: Option<String>,
    /// The name of the category (e.g. `"Food"`), resolved from `category_id`,
    /// or `null` when the transaction is uncategorized (spec 003, ticket T1).
    pub category_name: Option<String>,
    /// The note.
    pub note: String,
    /// The transaction date, `YYYY-MM-DD`.
    pub date: String,
    /// `income` or `expense`.
    #[serde(rename = "type")]
    pub transaction_type: String,
}

impl From<&TransactionWithCategory> for TransactionDto {
    fn from(view: &TransactionWithCategory) -> Self {
        let transaction = view.transaction();
        Self {
            id: transaction.id().to_string(),
            user_id: transaction.user_id().to_string(),
            amount: transaction.amount().to_string(),
            amount_cents: transaction.amount().to_cents(),
            category_id: transaction.category_id().map(|id| id.to_string()),
            category_name: view.category_name().map(|name| name.as_str().to_string()),
            note: transaction.note().as_str().to_string(),
            date: transaction.date().to_string(),
            transaction_type: transaction.transaction_type().as_str().to_string(),
        }
    }
}

async fn create_transaction(
    State(state): State<TransactionsState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // Authentication first: no valid bearer token -> 401 regardless of body.
    let Some(token) = bearer_token(&headers) else {
        return error_response(StatusCode::UNAUTHORIZED, "missing bearer token");
    };

    let request = match serde_json::from_slice::<CreateTransactionBody>(&body) {
        Ok(body) => CreateTransactionRequest::new(
            body.amount,
            body.category_id,
            body.note,
            body.date,
            body.transaction_type,
        ),
        Err(err) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                format!("invalid request body: {err}"),
            );
        }
    };

    match state.service.create(&token, request).await {
        Ok(transaction) => (
            StatusCode::CREATED,
            Json(TransactionDto::from(&transaction)),
        )
            .into_response(),
        Err(err) => match err {
            TransactionServiceError::Unauthorized => {
                error_response(StatusCode::UNAUTHORIZED, err.to_string())
            }
            TransactionServiceError::Validation(_) => {
                error_response(StatusCode::BAD_REQUEST, err.to_string())
            }
            TransactionServiceError::NotFound => {
                error_response(StatusCode::NOT_FOUND, err.to_string())
            }
            TransactionServiceError::Storage(_) => {
                error_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string())
            }
        },
    }
}

async fn list_transactions(State(state): State<TransactionsState>, headers: HeaderMap) -> Response {
    // Authentication first: no valid bearer token -> 401.
    let Some(token) = bearer_token(&headers) else {
        return error_response(StatusCode::UNAUTHORIZED, "missing bearer token");
    };

    match state.service.list(&token).await {
        Ok(transactions) => {
            let dtos: Vec<TransactionDto> = transactions.iter().map(TransactionDto::from).collect();
            (StatusCode::OK, Json(dtos)).into_response()
        }
        Err(err) => match err {
            TransactionServiceError::Unauthorized => {
                error_response(StatusCode::UNAUTHORIZED, err.to_string())
            }
            TransactionServiceError::Validation(_) => {
                error_response(StatusCode::BAD_REQUEST, err.to_string())
            }
            TransactionServiceError::NotFound => {
                error_response(StatusCode::NOT_FOUND, err.to_string())
            }
            TransactionServiceError::Storage(_) => {
                error_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string())
            }
        },
    }
}

async fn delete_transaction(
    State(state): State<TransactionsState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    // Authentication first: no valid bearer token -> 401.
    let Some(token) = bearer_token(&headers) else {
        return error_response(StatusCode::UNAUTHORIZED, "missing bearer token");
    };

    match state.service.delete(&token, &id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(err) => match err {
            TransactionServiceError::Unauthorized => {
                error_response(StatusCode::UNAUTHORIZED, err.to_string())
            }
            TransactionServiceError::Validation(_) => {
                error_response(StatusCode::BAD_REQUEST, err.to_string())
            }
            TransactionServiceError::NotFound => {
                error_response(StatusCode::NOT_FOUND, err.to_string())
            }
            TransactionServiceError::Storage(_) => {
                error_response(StatusCode::INTERNAL_SERVER_ERROR, err.to_string())
            }
        },
    }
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

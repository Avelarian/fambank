//! Inbound HTTP adapter for the metrics endpoints (spec 002, ticket T4):
//!
//! - `GET /metrics/spending-by-category?month=YYYY-MM` - 200 + a JSON array
//!   of per-category totals for the month (biggest spending first),
//! - `GET /metrics/savings-rate?month=YYYY-MM` - 200 + income, expenses, net
//!   savings (cents and decimal strings) and the savings rate in percent,
//! - `GET /metrics/monthly-overview?month=YYYY-MM` - 200 + income, expenses,
//!   net and transaction count for the month,
//! - `GET /metrics/category-trends?category_id={id}&months={n}&month=YYYY-MM`
//!   - 200 + the monthly totals of one category over the last n months
//!     (default 3, zero-filled, chronological),
//!
//! `month` is optional on all endpoints and defaults to the current month.
//! Every endpoint returns 401 without a valid `Authorization: Bearer` JWT,
//! 400 on malformed query parameters, 404 on an unknown category id, and
//! scopes all data to the authenticated user. All values are read from the
//! pre-computed `monthly_summaries` table.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::application::metrics_service::{
    CategorySpending, MetricsService, MetricsServiceError, MonthlyOverview, SavingsRate,
};
use crate::domain::metrics::CategoryMonthlyTotal;
use crate::domain::transaction::Money;

use super::ErrorResponse;

/// State for the metrics router.
#[derive(Clone)]
pub struct MetricsState {
    service: Arc<MetricsService>,
}

/// Builds the metrics router with the four `GET /metrics/*` endpoints.
pub fn metrics_router(service: Arc<MetricsService>) -> Router {
    Router::new()
        .route("/metrics/spending-by-category", get(spending_by_category))
        .route("/metrics/savings-rate", get(savings_rate))
        .route("/metrics/monthly-overview", get(monthly_overview))
        .route("/metrics/category-trends", get(category_trends))
        .with_state(MetricsState { service })
}

/// Optional `month` query parameter shared by all metrics endpoints.
#[derive(Clone, Debug, Deserialize)]
struct MonthQuery {
    /// `YYYY-MM`; defaults to the current month when omitted.
    month: Option<String>,
}

/// Query parameters of `GET /metrics/category-trends`.
#[derive(Clone, Debug, Deserialize)]
struct TrendsQuery {
    /// The category id (UUID); required.
    category_id: String,
    /// How many months to include; defaults to 3, at most 60.
    months: Option<u32>,
    /// The last month of the window, `YYYY-MM`; defaults to the current month.
    month: Option<String>,
}

/// One category's total in `GET /metrics/spending-by-category`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CategorySpendingDto {
    /// The category id (UUID).
    pub category_id: String,
    /// The category name.
    pub name: String,
    /// `income` or `expense`.
    #[serde(rename = "type")]
    pub category_type: String,
    /// The signed total in integer cents (negative for expenses).
    pub total_cents: i64,
    /// The signed total in decimal units, e.g. `"-15.50"`.
    pub amount: String,
    /// How many transactions went into the total.
    pub transaction_count: i64,
}

impl From<&CategorySpending> for CategorySpendingDto {
    fn from(spending: &CategorySpending) -> Self {
        Self {
            category_id: spending.category_id().to_string(),
            name: spending.name().as_str().to_string(),
            category_type: spending.category_type().as_str().to_string(),
            total_cents: spending.total_cents(),
            amount: spending.amount().to_string(),
            transaction_count: spending.transaction_count(),
        }
    }
}

/// Response body of `GET /metrics/savings-rate`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SavingsRateDto {
    /// The month, `YYYY-MM`.
    pub month: String,
    /// Income total in integer cents.
    pub income_cents: i64,
    /// Income total in decimal units, e.g. `"100.00"`.
    pub income: String,
    /// Expense total in integer cents (negative).
    pub expense_cents: i64,
    /// Expense total in decimal units, e.g. `"-18.75"`.
    pub expense: String,
    /// Net savings in integer cents (income + expenses).
    pub net_cents: i64,
    /// Net savings in decimal units, e.g. `"81.25"`.
    pub net: String,
    /// Savings rate in percent (net / income * 100), or `null` when the
    /// month has no income.
    pub savings_rate_percent: Option<f64>,
}

impl From<&SavingsRate> for SavingsRateDto {
    fn from(rate: &SavingsRate) -> Self {
        let totals = rate.totals();
        Self {
            month: rate.month().as_str(),
            income_cents: totals.income_cents(),
            income: Money::from_cents(totals.income_cents()).to_string(),
            expense_cents: totals.expense_cents(),
            expense: Money::from_cents(totals.expense_cents()).to_string(),
            net_cents: rate.net_cents(),
            net: rate.net().to_string(),
            savings_rate_percent: rate.savings_rate_percent(),
        }
    }
}

/// Response body of `GET /metrics/monthly-overview`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MonthlyOverviewDto {
    /// The month, `YYYY-MM`.
    pub month: String,
    /// Income total in integer cents.
    pub income_cents: i64,
    /// Income total in decimal units.
    pub income: String,
    /// Expense total in integer cents (negative).
    pub expense_cents: i64,
    /// Expense total in decimal units.
    pub expense: String,
    /// Net in integer cents (income + expenses).
    pub net_cents: i64,
    /// Net in decimal units.
    pub net: String,
    /// Number of transactions in the month (including uncategorized ones).
    pub transaction_count: i64,
}

impl From<&MonthlyOverview> for MonthlyOverviewDto {
    fn from(overview: &MonthlyOverview) -> Self {
        let totals = overview.totals();
        Self {
            month: overview.month().as_str(),
            income_cents: totals.income_cents(),
            income: Money::from_cents(totals.income_cents()).to_string(),
            expense_cents: totals.expense_cents(),
            expense: Money::from_cents(totals.expense_cents()).to_string(),
            net_cents: overview.net_cents(),
            net: overview.net().to_string(),
            transaction_count: totals.transaction_count(),
        }
    }
}

/// One month of `GET /metrics/category-trends`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CategoryTrendDto {
    /// The month, `YYYY-MM`.
    pub month: String,
    /// The signed total in integer cents for that month.
    pub total_cents: i64,
    /// The signed total in decimal units, e.g. `"-10.00"`.
    pub amount: String,
    /// How many transactions went into the total.
    pub transaction_count: i64,
}

impl From<&CategoryMonthlyTotal> for CategoryTrendDto {
    fn from(point: &CategoryMonthlyTotal) -> Self {
        Self {
            month: point.month().as_str(),
            total_cents: point.total_cents(),
            amount: Money::from_cents(point.total_cents()).to_string(),
            transaction_count: point.transaction_count(),
        }
    }
}

async fn spending_by_category(
    State(state): State<MetricsState>,
    headers: HeaderMap,
    query: Result<Query<MonthQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    // Authentication first: no valid bearer token -> 401.
    let Some(token) = bearer_token(&headers) else {
        return error_response(StatusCode::UNAUTHORIZED, "missing bearer token");
    };
    let Ok(Query(query)) = query else {
        return error_response(StatusCode::BAD_REQUEST, "invalid query parameters");
    };

    match state
        .service
        .spending_by_category(&token, query.month.as_deref())
        .await
    {
        Ok(spending) => {
            let dtos: Vec<CategorySpendingDto> =
                spending.iter().map(CategorySpendingDto::from).collect();
            (StatusCode::OK, Json(dtos)).into_response()
        }
        Err(err) => service_error_response(err),
    }
}

async fn savings_rate(
    State(state): State<MetricsState>,
    headers: HeaderMap,
    query: Result<Query<MonthQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    let Some(token) = bearer_token(&headers) else {
        return error_response(StatusCode::UNAUTHORIZED, "missing bearer token");
    };
    let Ok(Query(query)) = query else {
        return error_response(StatusCode::BAD_REQUEST, "invalid query parameters");
    };

    match state
        .service
        .savings_rate(&token, query.month.as_deref())
        .await
    {
        Ok(rate) => (StatusCode::OK, Json(SavingsRateDto::from(&rate))).into_response(),
        Err(err) => service_error_response(err),
    }
}

async fn monthly_overview(
    State(state): State<MetricsState>,
    headers: HeaderMap,
    query: Result<Query<MonthQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    let Some(token) = bearer_token(&headers) else {
        return error_response(StatusCode::UNAUTHORIZED, "missing bearer token");
    };
    let Ok(Query(query)) = query else {
        return error_response(StatusCode::BAD_REQUEST, "invalid query parameters");
    };

    match state
        .service
        .monthly_overview(&token, query.month.as_deref())
        .await
    {
        Ok(overview) => (StatusCode::OK, Json(MonthlyOverviewDto::from(&overview))).into_response(),
        Err(err) => service_error_response(err),
    }
}

async fn category_trends(
    State(state): State<MetricsState>,
    headers: HeaderMap,
    query: Result<Query<TrendsQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    let Some(token) = bearer_token(&headers) else {
        return error_response(StatusCode::UNAUTHORIZED, "missing bearer token");
    };
    let Ok(Query(query)) = query else {
        return error_response(StatusCode::BAD_REQUEST, "invalid query parameters");
    };

    match state
        .service
        .category_trends(
            &token,
            &query.category_id,
            query.months,
            query.month.as_deref(),
        )
        .await
    {
        Ok(points) => {
            let dtos: Vec<CategoryTrendDto> = points.iter().map(CategoryTrendDto::from).collect();
            (StatusCode::OK, Json(dtos)).into_response()
        }
        Err(err) => service_error_response(err),
    }
}

/// Maps a [`MetricsServiceError`] onto an HTTP status + JSON error body.
fn service_error_response(err: MetricsServiceError) -> Response {
    let status = match &err {
        MetricsServiceError::Unauthorized => StatusCode::UNAUTHORIZED,
        MetricsServiceError::Validation(_) => StatusCode::BAD_REQUEST,
        MetricsServiceError::NotFound => StatusCode::NOT_FOUND,
        MetricsServiceError::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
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

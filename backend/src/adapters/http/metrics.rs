//! Inbound HTTP adapter for the metrics endpoints (spec 002, ticket T4):
//!
//! - `GET /metrics/spending-by-category?month=YYYY-MM` — per-category totals
//!   for the month (200; default month = current month),
//! - `GET /metrics/savings-rate?month=YYYY-MM` — income, expenses, net
//!   savings (€ and %) for the month (200),
//! - `GET /metrics/monthly-overview?month=YYYY-MM` — income, expenses, net
//!   and transaction count for the month (200),
//! - `GET /metrics/category-trends?category_id={id}&months={n}` — monthly
//!   totals of the category over the last n months, default 3 (200),
//!
//! all scoped to the authenticated user and requiring a valid
//! `Authorization: Bearer` JWT (401 without one; 400 on a malformed `month`,
//! `category_id` or `months` parameter; 404 on an unknown category id).
//!
//! All endpoints read the pre-computed `monthly_summaries` table.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::application::metrics_service::MonthlyOverview;
use crate::application::metrics_service::{MetricsService, MetricsServiceError, SavingsRate};
use crate::domain::metrics::{CategoryMonthlyTotal, CategorySpending};
use crate::domain::transaction::Money;

use super::ErrorResponse;

/// State for the metrics router.
#[derive(Clone)]
pub struct MetricsState {
    service: Arc<MetricsService>,
}

/// Builds the metrics router with the four metrics endpoints.
pub fn metrics_router(service: Arc<MetricsService>) -> Router {
    Router::new()
        .route("/metrics/spending-by-category", get(spending_by_category))
        .route("/metrics/savings-rate", get(savings_rate))
        .route("/metrics/monthly-overview", get(monthly_overview))
        .route("/metrics/category-trends", get(category_trends))
        .with_state(MetricsState { service })
}

/// Query parameters shared by the metrics endpoints.
#[derive(Clone, Debug, Deserialize)]
struct MetricsQuery {
    /// Optional `YYYY-MM` month, defaults to the current month.
    month: Option<String>,
    /// Category id for `/metrics/category-trends`.
    category_id: Option<String>,
    /// Number of months for `/metrics/category-trends` (default 3).
    months: Option<u32>,
}

/// One category's total for a month, as returned by
/// `GET /metrics/spending-by-category`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CategorySpendingDto {
    /// The category id (UUID).
    pub category_id: String,
    /// The category name.
    pub category_name: String,
    /// `income` or `expense`.
    #[serde(rename = "type")]
    pub category_type: String,
    /// The signed total in integer cents, e.g. `-1550` (negative = spent).
    pub total_cents: i64,
    /// The total in decimal units, e.g. `"-15.50"`.
    pub total: String,
    /// How many transactions went into this total.
    pub transaction_count: i64,
}

impl From<&CategorySpending> for CategorySpendingDto {
    fn from(spending: &CategorySpending) -> Self {
        Self {
            category_id: spending.category_id().to_string(),
            category_name: spending.category_name().to_string(),
            category_type: spending.category_type().as_str().to_string(),
            total_cents: spending.total_cents(),
            total: Money::from_cents(spending.total_cents()).to_string(),
            transaction_count: spending.transaction_count(),
        }
    }
}

/// Savings rate of a month, as returned by `GET /metrics/savings-rate`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SavingsRateDto {
    /// The `YYYY-MM` month.
    pub month: String,
    /// Total income in integer cents.
    pub income_cents: i64,
    /// Total income in decimal units, e.g. `"1000.00"`.
    pub income: String,
    /// Total expenses in integer cents (positive magnitude).
    pub expense_cents: i64,
    /// Total expenses in decimal units, e.g. `"22.75"`.
    pub expenses: String,
    /// Net savings in integer cents (income - expenses, signed).
    pub net_cents: i64,
    /// Net savings in decimal units, e.g. `"977.25"`.
    pub net: String,
    /// Savings rate as a percentage of the income (rounded to 2 decimals),
    /// or `null` when the month has no income.
    pub savings_rate_percent: Option<f64>,
}

impl From<&SavingsRate> for SavingsRateDto {
    fn from(rate: &SavingsRate) -> Self {
        Self {
            month: rate.month.as_str(),
            income_cents: rate.income_cents,
            income: Money::from_cents(rate.income_cents).to_string(),
            expense_cents: rate.expense_cents,
            expenses: Money::from_cents(rate.expense_cents).to_string(),
            net_cents: rate.net_cents,
            net: Money::from_cents(rate.net_cents).to_string(),
            savings_rate_percent: rate.savings_rate_percent,
        }
    }
}

/// Monthly overview, as returned by `GET /metrics/monthly-overview`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MonthlyOverviewDto {
    /// The `YYYY-MM` month.
    pub month: String,
    /// Total income in integer cents.
    pub income_cents: i64,
    /// Total income in decimal units.
    pub income: String,
    /// Total expenses in integer cents (positive magnitude).
    pub expense_cents: i64,
    /// Total expenses in decimal units.
    pub expenses: String,
    /// Net savings in integer cents (income - expenses, signed).
    pub net_cents: i64,
    /// Net savings in decimal units.
    pub net: String,
    /// Number of transactions in the month.
    pub transaction_count: i64,
}

impl From<&MonthlyOverview> for MonthlyOverviewDto {
    fn from(overview: &MonthlyOverview) -> Self {
        Self {
            month: overview.month.as_str(),
            income_cents: overview.income_cents,
            income: Money::from_cents(overview.income_cents).to_string(),
            expense_cents: overview.expense_cents,
            expenses: Money::from_cents(overview.expense_cents).to_string(),
            net_cents: overview.net_cents,
            net: Money::from_cents(overview.net_cents).to_string(),
            transaction_count: overview.transaction_count,
        }
    }
}

/// One month of a category trend, as returned by
/// `GET /metrics/category-trends`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CategoryTrendDto {
    /// The `YYYY-MM` month.
    pub month: String,
    /// The signed total in integer cents, e.g. `-1550`.
    pub total_cents: i64,
    /// The total in decimal units, e.g. `"-15.50"`.
    pub total: String,
    /// How many transactions went into this month.
    pub transaction_count: i64,
}

impl From<&CategoryMonthlyTotal> for CategoryTrendDto {
    fn from(point: &CategoryMonthlyTotal) -> Self {
        Self {
            month: point.month().as_str(),
            total_cents: point.total_cents(),
            total: Money::from_cents(point.total_cents()).to_string(),
            transaction_count: point.transaction_count(),
        }
    }
}

async fn spending_by_category(
    State(state): State<MetricsState>,
    headers: HeaderMap,
    Query(query): Query<MetricsQuery>,
) -> Response {
    // Authentication first: no valid bearer token -> 401.
    let Some(token) = bearer_token(&headers) else {
        return error_response(StatusCode::UNAUTHORIZED, "missing bearer token");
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
    Query(query): Query<MetricsQuery>,
) -> Response {
    let Some(token) = bearer_token(&headers) else {
        return error_response(StatusCode::UNAUTHORIZED, "missing bearer token");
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
    Query(query): Query<MetricsQuery>,
) -> Response {
    let Some(token) = bearer_token(&headers) else {
        return error_response(StatusCode::UNAUTHORIZED, "missing bearer token");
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
    Query(query): Query<MetricsQuery>,
) -> Response {
    let Some(token) = bearer_token(&headers) else {
        return error_response(StatusCode::UNAUTHORIZED, "missing bearer token");
    };

    // `category_id` is required on this endpoint.
    let Some(category_id) = query.category_id else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "missing required query parameter: category_id",
        );
    };

    match state
        .service
        .category_trends(&token, &category_id, query.months, query.month.as_deref())
        .await
    {
        Ok(trend) => {
            let dtos: Vec<CategoryTrendDto> = trend.iter().map(CategoryTrendDto::from).collect();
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

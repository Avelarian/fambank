//! HTTP-level tests for the metrics endpoints served by
//! `adapters::http::app_router` (spec 002, ticket T4):
//!
//! - `GET /metrics/spending-by-category?month=YYYY-MM` - 200 + per-category
//!   totals for the month (optional `month`, defaults to the current month),
//! - `GET /metrics/savings-rate?month=YYYY-MM` - 200 + income, expenses, net
//!   savings in cents and euros plus the savings rate in percent,
//! - `GET /metrics/monthly-overview?month=YYYY-MM` - 200 + income, expenses,
//!   net and transaction count for the month,
//! - `GET /metrics/category-trends?category_id={id}&months={n}` - 200 +
//!   monthly totals for one category over the last n months (default 3),
//! - `DELETE /transactions/{id}` - 204; the pre-computed monthly summaries
//!   are retracted atomically, so the metrics reflect the deletion,
//! - every endpoint returns 401 without a valid bearer JWT, 400 on malformed
//!   query parameters and scopes all data to the authenticated user.
//!
//! The tests wire the real auth service (in-memory users, argon2, HS256), the
//! in-memory transaction/metrics/category adapters (which maintain the
//! monthly summaries exactly like the Postgres adapter does) and a fixed
//! clock so the "current month" is deterministic (2023-11).

use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt;

use fambank_backend::adapters::http::app_router;
use fambank_backend::adapters::jwt::Hs256TokenIssuer;
use fambank_backend::adapters::memory::{
    InMemoryCategoryRepository, InMemoryMetricsRepository, InMemoryStore,
    InMemoryTransactionRepository, InMemoryUserRepository,
};
use fambank_backend::adapters::password::Argon2PasswordHasher;
use fambank_backend::application::auth_service::AuthService;
use fambank_backend::application::category_service::CategoryService;
use fambank_backend::application::metrics_service::MetricsService;
use fambank_backend::application::transaction_service::TransactionService;
use fambank_backend::ports::Clock;

/// 2023-11-14T22:13:20Z, so the fixed clock's "current month" is 2023-11.
const NOW: u64 = 1_700_000_000;
const CURRENT_MONTH: &str = "2023-11";
const SECRET: &str = "metrics-test-secret";

/// Predefined category ids, matching the seed migration.
const FOOD_ID: &str = "00000000-0000-0000-0000-000000000001";
const TRANSPORT_ID: &str = "00000000-0000-0000-0000-000000000002";
const SALARY_ID: &str = "00000000-0000-0000-0000-000000000009";

struct FixedClock(u64);

impl Clock for FixedClock {
    fn now(&self) -> u64 {
        self.0
    }
}

// ------------------------------------------------------------------- app ----

fn app() -> Router {
    let tokens: Arc<Hs256TokenIssuer> = Arc::new(Hs256TokenIssuer::new(SECRET));
    let clock: Arc<FixedClock> = Arc::new(FixedClock(NOW));
    let auth = Arc::new(AuthService::new(
        Arc::new(InMemoryUserRepository::new()),
        Arc::new(Argon2PasswordHasher::new()),
        tokens.clone(),
        clock.clone(),
    ));
    let store = Arc::new(InMemoryStore::new());
    let category_repo = Arc::new(InMemoryCategoryRepository::seeded(store.clone()));
    let transaction_service = Arc::new(TransactionService::new(
        Arc::new(InMemoryTransactionRepository::new(store.clone())),
        category_repo.clone(),
        tokens.clone(),
        clock.clone(),
    ));
    let category_service = Arc::new(CategoryService::new(
        category_repo.clone(),
        tokens.clone(),
        clock.clone(),
    ));
    let metrics_service = Arc::new(MetricsService::new(
        Arc::new(InMemoryMetricsRepository::new(store)),
        category_repo,
        tokens,
        clock,
    ));
    app_router(auth, transaction_service, category_service, metrics_service)
}

// --------------------------------------------------------------- helpers ----

async fn request(
    app: &Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let body = match body {
        Some(value) => {
            builder = builder.header("content-type", "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .expect("request must execute");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

async fn get(app: &Router, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
    request(app, "GET", uri, token, None).await
}

async fn post(app: &Router, uri: &str, token: Option<&str>, body: Value) -> (StatusCode, Value) {
    request(app, "POST", uri, token, Some(body)).await
}

async fn delete(app: &Router, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
    request(app, "DELETE", uri, token, None).await
}

/// Registers a user through the real auth endpoint and returns its JWT.
async fn register(app: &Router, email: &str) -> String {
    let (status, body) = post(
        app,
        "/auth/register",
        None,
        json!({"email": email, "password": "password123"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    body["token"].as_str().unwrap().to_string()
}

/// Creates a transaction through the API and returns its id.
async fn create_transaction(
    app: &Router,
    token: &str,
    amount: f64,
    category_id: Option<&str>,
    date: &str,
    transaction_type: &str,
) -> String {
    let (status, body) = post(
        app,
        "/transactions",
        Some(token),
        json!({
            "amount": amount,
            "category_id": category_id,
            "note": "",
            "date": date,
            "type": transaction_type,
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "setup transaction failed: {body}"
    );
    body["id"].as_str().unwrap().to_string()
}

// ------------------------------------------- GET /metrics/spending-by-category

#[tokio::test]
async fn spending_by_category_without_a_token_is_401() {
    let app = app();
    let (status, _) = get(&app, "/metrics/spending-by-category", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn spending_by_category_with_an_invalid_token_is_401() {
    let app = app();
    let (status, _) = get(&app, "/metrics/spending-by-category", Some("not-a-jwt")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn spending_by_category_returns_per_category_totals_for_the_month() {
    let app = app();
    let token = register(&app, "spending@example.com").await;
    create_transaction(&app, &token, 10.00, Some(FOOD_ID), "2023-11-05", "expense").await;
    create_transaction(&app, &token, 5.50, Some(FOOD_ID), "2023-11-20", "expense").await;
    create_transaction(
        &app,
        &token,
        3.25,
        Some(TRANSPORT_ID),
        "2023-11-07",
        "expense",
    )
    .await;
    create_transaction(
        &app,
        &token,
        100.00,
        Some(SALARY_ID),
        "2023-11-01",
        "income",
    )
    .await;

    let (status, body) = get(
        &app,
        &format!("/metrics/spending-by-category?month={CURRENT_MONTH}"),
        Some(&token),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let list = body.as_array().expect("a JSON array of category totals");
    assert_eq!(list.len(), 3, "one row per category with transactions");
    // Ordered by total_cents ascending: biggest spending first.
    assert_eq!(list[0]["category_id"], FOOD_ID);
    assert_eq!(list[0]["name"], "Food");
    assert_eq!(list[0]["type"], "expense");
    assert_eq!(list[0]["total_cents"], -1550);
    assert_eq!(list[0]["amount"], "-15.50");
    assert_eq!(list[0]["transaction_count"], 2);
    assert_eq!(list[1]["category_id"], TRANSPORT_ID);
    assert_eq!(list[1]["total_cents"], -325);
    assert_eq!(list[1]["transaction_count"], 1);
    assert_eq!(list[2]["category_id"], SALARY_ID);
    assert_eq!(list[2]["total_cents"], 10000);
    assert_eq!(list[2]["type"], "income");
    assert_eq!(list[2]["transaction_count"], 1);
}

#[tokio::test]
async fn spending_by_category_defaults_to_the_current_month() {
    let app = app();
    let token = register(&app, "default-month@example.com").await;
    // Fixed clock is 2023-11; a 2023-10 transaction must not show up unless
    // the month is requested explicitly.
    create_transaction(&app, &token, 10.00, Some(FOOD_ID), "2023-11-05", "expense").await;
    create_transaction(&app, &token, 99.00, Some(FOOD_ID), "2023-10-05", "expense").await;

    let (status, body) = get(&app, "/metrics/spending-by-category", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    let list = body.as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["total_cents"], -1000);
    assert_eq!(list[0]["transaction_count"], 1);

    let (status, body) = get(
        &app,
        "/metrics/spending-by-category?month=2023-10",
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let list = body.as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["total_cents"], -9900);
}

#[tokio::test]
async fn spending_by_category_ignores_other_users_transactions() {
    let app = app();
    let alice = register(&app, "alice@example.com").await;
    let bob = register(&app, "bob@example.com").await;
    create_transaction(&app, &alice, 10.00, Some(FOOD_ID), "2023-11-05", "expense").await;
    create_transaction(&app, &bob, 50.00, Some(FOOD_ID), "2023-11-05", "expense").await;

    let (status, body) = get(
        &app,
        &format!("/metrics/spending-by-category?month={CURRENT_MONTH}"),
        Some(&alice),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let list = body.as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["total_cents"], -1000, "only alice's own total");
}

#[tokio::test]
async fn spending_by_category_with_a_malformed_month_is_400() {
    let app = app();
    let token = register(&app, "bad-month@example.com").await;
    for uri in [
        "/metrics/spending-by-category?month=2023-13",
        "/metrics/spending-by-category?month=2023-1",
        "/metrics/spending-by-category?month=abc",
        "/metrics/spending-by-category?month=2023-11-01",
    ] {
        let (status, _) = get(&app, uri, Some(&token)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri} must be rejected");
    }
}

// --------------------------------------------------- GET /metrics/savings-rate

#[tokio::test]
async fn savings_rate_without_a_token_is_401() {
    let app = app();
    let (status, _) = get(&app, "/metrics/savings-rate", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn savings_rate_returns_income_expenses_net_and_percent() {
    let app = app();
    let token = register(&app, "savings@example.com").await;
    create_transaction(
        &app,
        &token,
        100.00,
        Some(SALARY_ID),
        "2023-11-01",
        "income",
    )
    .await;
    create_transaction(&app, &token, 15.50, Some(FOOD_ID), "2023-11-05", "expense").await;
    create_transaction(
        &app,
        &token,
        3.25,
        Some(TRANSPORT_ID),
        "2023-11-07",
        "expense",
    )
    .await;

    let (status, body) = get(
        &app,
        &format!("/metrics/savings-rate?month={CURRENT_MONTH}"),
        Some(&token),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["month"], CURRENT_MONTH);
    assert_eq!(body["income_cents"], 10000);
    assert_eq!(body["income"], "100.00");
    assert_eq!(body["expense_cents"], -1875);
    assert_eq!(body["expense"], "-18.75");
    assert_eq!(body["net_cents"], 8125);
    assert_eq!(body["net"], "81.25");
    assert_eq!(body["savings_rate_percent"], 81.25);
}

#[tokio::test]
async fn savings_rate_with_no_income_has_a_null_percent() {
    let app = app();
    let token = register(&app, "no-income@example.com").await;
    create_transaction(&app, &token, 15.50, Some(FOOD_ID), "2023-11-05", "expense").await;

    let (status, body) = get(
        &app,
        &format!("/metrics/savings-rate?month={CURRENT_MONTH}"),
        Some(&token),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["income_cents"], 0);
    assert_eq!(body["expense_cents"], -1550);
    assert_eq!(body["net_cents"], -1550);
    assert_eq!(body["savings_rate_percent"], Value::Null);
}

#[tokio::test]
async fn savings_rate_defaults_to_the_current_month_and_scopes_to_the_user() {
    let app = app();
    let alice = register(&app, "alice-savings@example.com").await;
    let bob = register(&app, "bob-savings@example.com").await;
    create_transaction(
        &app,
        &alice,
        100.00,
        Some(SALARY_ID),
        "2023-11-01",
        "income",
    )
    .await;
    create_transaction(&app, &bob, 100.00, Some(SALARY_ID), "2023-11-01", "income").await;
    create_transaction(&app, &bob, 40.00, Some(FOOD_ID), "2023-11-02", "expense").await;

    let (status, body) = get(&app, "/metrics/savings-rate", Some(&alice)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["month"], CURRENT_MONTH);
    assert_eq!(body["income_cents"], 10000);
    assert_eq!(body["expense_cents"], 0);
    assert_eq!(body["net_cents"], 10000);
    assert_eq!(body["savings_rate_percent"], 100.0);
}

#[tokio::test]
async fn savings_rate_with_a_malformed_month_is_400() {
    let app = app();
    let token = register(&app, "bad-month-savings@example.com").await;
    let (status, _) = get(&app, "/metrics/savings-rate?month=11-2023", Some(&token)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

// ----------------------------------------------- GET /metrics/monthly-overview

#[tokio::test]
async fn monthly_overview_without_a_token_is_401() {
    let app = app();
    let (status, _) = get(&app, "/metrics/monthly-overview", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn monthly_overview_returns_income_expenses_net_and_transaction_count() {
    let app = app();
    let token = register(&app, "overview@example.com").await;
    create_transaction(
        &app,
        &token,
        100.00,
        Some(SALARY_ID),
        "2023-11-01",
        "income",
    )
    .await;
    create_transaction(&app, &token, 15.50, Some(FOOD_ID), "2023-11-05", "expense").await;
    create_transaction(
        &app,
        &token,
        3.25,
        Some(TRANSPORT_ID),
        "2023-11-07",
        "expense",
    )
    .await;
    // An uncategorized transaction still counts towards the overview.
    create_transaction(&app, &token, 1.00, None, "2023-11-08", "expense").await;
    // A transaction in another month must not be counted.
    create_transaction(&app, &token, 99.00, Some(FOOD_ID), "2023-10-31", "expense").await;

    let (status, body) = get(
        &app,
        &format!("/metrics/monthly-overview?month={CURRENT_MONTH}"),
        Some(&token),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["month"], CURRENT_MONTH);
    assert_eq!(body["income_cents"], 10000);
    assert_eq!(body["income"], "100.00");
    assert_eq!(body["expense_cents"], -1975);
    assert_eq!(body["expense"], "-19.75");
    assert_eq!(body["net_cents"], 8025);
    assert_eq!(body["net"], "80.25");
    assert_eq!(body["transaction_count"], 4);
}

#[tokio::test]
async fn monthly_overview_defaults_to_the_current_month() {
    let app = app();
    let token = register(&app, "overview-default@example.com").await;
    create_transaction(&app, &token, 10.00, Some(FOOD_ID), "2023-11-05", "expense").await;

    let (status, body) = get(&app, "/metrics/monthly-overview", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["month"], CURRENT_MONTH);
    assert_eq!(body["expense_cents"], -1000);
    assert_eq!(body["transaction_count"], 1);
}

#[tokio::test]
async fn monthly_overview_with_a_malformed_month_is_400() {
    let app = app();
    let token = register(&app, "overview-bad-month@example.com").await;
    let (status, _) = get(
        &app,
        "/metrics/monthly-overview?month=2023-00",
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

// --------------------------------------------- GET /metrics/category-trends

#[tokio::test]
async fn category_trends_without_a_token_is_401() {
    let app = app();
    let (status, _) = get(
        &app,
        &format!("/metrics/category-trends?category_id={FOOD_ID}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn category_trends_returns_zero_filled_monthly_totals_in_order() {
    let app = app();
    let token = register(&app, "trends@example.com").await;
    create_transaction(&app, &token, 10.00, Some(FOOD_ID), "2023-09-05", "expense").await;
    create_transaction(&app, &token, 15.50, Some(FOOD_ID), "2023-11-05", "expense").await;
    create_transaction(
        &app,
        &token,
        99.00,
        Some(TRANSPORT_ID),
        "2023-11-05",
        "expense",
    )
    .await;

    let (status, body) = get(
        &app,
        &format!("/metrics/category-trends?category_id={FOOD_ID}&months=3&month=2023-11"),
        Some(&token),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let list = body.as_array().expect("a JSON array of monthly totals");
    assert_eq!(list.len(), 3, "exactly n months, zero-filled");
    // Chronological order, ending at the requested month.
    assert_eq!(list[0]["month"], "2023-09");
    assert_eq!(list[0]["total_cents"], -1000);
    assert_eq!(list[0]["amount"], "-10.00");
    assert_eq!(list[0]["transaction_count"], 1);
    assert_eq!(list[1]["month"], "2023-10");
    assert_eq!(list[1]["total_cents"], 0);
    assert_eq!(list[1]["transaction_count"], 0);
    assert_eq!(list[2]["month"], "2023-11");
    assert_eq!(list[2]["total_cents"], -1550);
    assert_eq!(list[2]["transaction_count"], 1);
}

#[tokio::test]
async fn category_trends_defaults_to_three_months_ending_at_the_current_month() {
    let app = app();
    let token = register(&app, "trends-default@example.com").await;
    create_transaction(&app, &token, 10.00, Some(FOOD_ID), "2023-11-05", "expense").await;

    let (status, body) = get(
        &app,
        &format!("/metrics/category-trends?category_id={FOOD_ID}"),
        Some(&token),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let list = body.as_array().unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!(list[0]["month"], "2023-09");
    assert_eq!(list[1]["month"], "2023-10");
    assert_eq!(list[2]["month"], CURRENT_MONTH);
    assert_eq!(list[2]["total_cents"], -1000);
}

#[tokio::test]
async fn category_trends_scopes_to_the_authenticated_user() {
    let app = app();
    let alice = register(&app, "alice-trends@example.com").await;
    let bob = register(&app, "bob-trends@example.com").await;
    create_transaction(&app, &bob, 50.00, Some(FOOD_ID), "2023-11-05", "expense").await;

    let (status, body) = get(
        &app,
        &format!("/metrics/category-trends?category_id={FOOD_ID}&months=1&month=2023-11"),
        Some(&alice),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let list = body.as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["total_cents"], 0, "alice has no food spending");
    assert_eq!(list[0]["transaction_count"], 0);
}

#[tokio::test]
async fn category_trends_with_an_unknown_category_is_404() {
    let app = app();
    let token = register(&app, "trends-unknown@example.com").await;
    let ghost = "00000000-0000-0000-0000-00000000ffff";
    let (status, _) = get(
        &app,
        &format!("/metrics/category-trends?category_id={ghost}"),
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn category_trends_with_a_malformed_category_id_is_400() {
    let app = app();
    let token = register(&app, "trends-malformed@example.com").await;
    let (status, _) = get(
        &app,
        "/metrics/category-trends?category_id=not-a-uuid",
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn category_trends_without_a_category_id_is_400() {
    let app = app();
    let token = register(&app, "trends-missing@example.com").await;
    let (status, _) = get(&app, "/metrics/category-trends", Some(&token)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn category_trends_with_invalid_months_is_400() {
    let app = app();
    let token = register(&app, "trends-bad-months@example.com").await;
    for uri in [
        &format!("/metrics/category-trends?category_id={FOOD_ID}&months=0"),
        &format!("/metrics/category-trends?category_id={FOOD_ID}&months=61"),
        &format!("/metrics/category-trends?category_id={FOOD_ID}&months=abc"),
    ] {
        let (status, _) = get(&app, uri, Some(&token)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri} must be rejected");
    }
}

// ------------------------------- summaries updated atomically on create/delete

#[tokio::test]
async fn deleting_a_transaction_retracts_its_monthly_summary() {
    let app = app();
    let token = register(&app, "delete-tx@example.com").await;
    let tx_id =
        create_transaction(&app, &token, 10.00, Some(FOOD_ID), "2023-11-05", "expense").await;
    create_transaction(&app, &token, 5.00, Some(FOOD_ID), "2023-11-06", "expense").await;

    let (status, body) = get(
        &app,
        &format!("/metrics/spending-by-category?month={CURRENT_MONTH}"),
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.as_array().unwrap()[0]["total_cents"], -1500);
    assert_eq!(body.as_array().unwrap()[0]["transaction_count"], 2);

    let (status, _) = delete(&app, &format!("/transactions/{tx_id}"), Some(&token)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, body) = get(
        &app,
        &format!("/metrics/spending-by-category?month={CURRENT_MONTH}"),
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let list = body.as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["total_cents"], -500, "only the remaining tx");
    assert_eq!(list[0]["transaction_count"], 1);

    let (status, body) = get(
        &app,
        &format!("/metrics/monthly-overview?month={CURRENT_MONTH}"),
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["expense_cents"], -500);
    assert_eq!(body["transaction_count"], 1);
}

#[tokio::test]
async fn deleting_the_last_transaction_of_a_category_removes_its_summary_row() {
    let app = app();
    let token = register(&app, "delete-last@example.com").await;
    let tx_id =
        create_transaction(&app, &token, 10.00, Some(FOOD_ID), "2023-11-05", "expense").await;

    let (status, _) = delete(&app, &format!("/transactions/{tx_id}"), Some(&token)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, body) = get(
        &app,
        &format!("/metrics/spending-by-category?month={CURRENT_MONTH}"),
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.as_array().unwrap().len(), 0);

    let (status, body) = get(
        &app,
        &format!("/metrics/monthly-overview?month={CURRENT_MONTH}"),
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["expense_cents"], 0);
    assert_eq!(body["transaction_count"], 0);
}

#[tokio::test]
async fn delete_transaction_without_a_token_is_401() {
    let app = app();
    let token = register(&app, "delete-no-token@example.com").await;
    let tx_id =
        create_transaction(&app, &token, 10.00, Some(FOOD_ID), "2023-11-05", "expense").await;
    let (status, _) = delete(&app, &format!("/transactions/{tx_id}"), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn delete_transaction_with_an_unknown_id_is_404() {
    let app = app();
    let token = register(&app, "delete-unknown@example.com").await;
    let (status, _) = delete(
        &app,
        "/transactions/00000000-0000-0000-0000-00000000ffff",
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn delete_transaction_with_a_malformed_id_is_400() {
    let app = app();
    let token = register(&app, "delete-malformed@example.com").await;
    let (status, _) = delete(&app, "/transactions/not-a-uuid", Some(&token)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn delete_transaction_only_deletes_the_callers_own_transaction() {
    let app = app();
    let alice = register(&app, "alice-delete@example.com").await;
    let bob = register(&app, "bob-delete@example.com").await;
    let bobs_tx =
        create_transaction(&app, &bob, 10.00, Some(FOOD_ID), "2023-11-05", "expense").await;

    // Alice cannot delete Bob's transaction.
    let (status, _) = delete(&app, &format!("/transactions/{bobs_tx}"), Some(&alice)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, body) = get(
        &app,
        &format!("/metrics/monthly-overview?month={CURRENT_MONTH}"),
        Some(&bob),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["transaction_count"], 1, "bob's tx is untouched");
}

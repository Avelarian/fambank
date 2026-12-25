//! HTTP-level tests for the metrics endpoints served by
//! `adapters::http::app_router` (spec 002, ticket T4):
//!
//! - `GET /metrics/spending-by-category?month=YYYY-MM` — 200 + per-category
//!   totals for the month (default: current month),
//! - `GET /metrics/savings-rate?month=YYYY-MM` — 200 + income, expenses, net
//!   (€ and %) for the month,
//! - `GET /metrics/monthly-overview?month=YYYY-MM` — 200 + income, expenses,
//!   net, transaction count for the month,
//! - `GET /metrics/category-trends?category_id={id}&months={n}` — 200 + the
//!   monthly totals of that category over the last n months (default 3),
//! - every endpoint returns 401 without a valid bearer JWT, 400 on a
//!   malformed month / category_id / months parameter,
//! - all data is scoped to the authenticated user,
//! - the pre-computed `MonthlySummary` rows are updated atomically on
//!   transaction create and delete (so the metrics move with them).
//!
//! The tests wire the real auth service (in-memory users, argon2, HS256) plus
//! the in-memory transaction/metrics adapters, which maintain the monthly
//! summaries exactly like the Postgres adapter does inside its transaction.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt;

use fambank_backend::adapters::http::app_router;
use fambank_backend::adapters::jwt::Hs256TokenIssuer;
use fambank_backend::adapters::memory::{
    InMemoryMetricsRepository, InMemoryStore, InMemoryTransactionRepository, InMemoryUserRepository,
};
use fambank_backend::adapters::password::Argon2PasswordHasher;
use fambank_backend::application::auth_service::AuthService;
use fambank_backend::application::category_service::CategoryService;
use fambank_backend::application::metrics_service::MetricsService;
use fambank_backend::application::transaction_service::TransactionService;
use fambank_backend::domain::category::{
    Category, CategoryId, CategoryName, CategoryRepository, CategoryRepositoryError, CategoryType,
};
use fambank_backend::ports::Clock;

/// 2023-11-14T22:13:20Z: the fixed clock makes "current month" = 2023-11.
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

/// In-memory [`CategoryRepository`], seeded with the 9 predefined categories
/// (same fixed ids as the migration).
struct StubCategoryRepository {
    categories: Mutex<HashMap<CategoryId, Category>>,
}

impl StubCategoryRepository {
    fn seeded() -> Self {
        let predefined = [
            (FOOD_ID, "Food", CategoryType::Expense),
            (TRANSPORT_ID, "Transport", CategoryType::Expense),
            (
                "00000000-0000-0000-0000-000000000003",
                "Clothes",
                CategoryType::Expense,
            ),
            (
                "00000000-0000-0000-0000-000000000004",
                "Housing",
                CategoryType::Expense,
            ),
            (
                "00000000-0000-0000-0000-000000000005",
                "Leisure",
                CategoryType::Expense,
            ),
            (
                "00000000-0000-0000-0000-000000000006",
                "Health",
                CategoryType::Expense,
            ),
            (
                "00000000-0000-0000-0000-000000000007",
                "Education",
                CategoryType::Expense,
            ),
            (
                "00000000-0000-0000-0000-000000000008",
                "Other",
                CategoryType::Expense,
            ),
            (SALARY_ID, "Salary", CategoryType::Income),
        ];
        let categories = predefined
            .iter()
            .map(|(id, name, category_type)| {
                let category = Category::reconstitute(
                    CategoryId::from_str(id).expect("fixed uuid"),
                    CategoryName::new(*name).expect("valid name"),
                    *category_type,
                    true,
                    0,
                );
                (category.id(), category)
            })
            .collect();
        Self {
            categories: Mutex::new(categories),
        }
    }
}

#[async_trait]
impl CategoryRepository for StubCategoryRepository {
    async fn save(&self, category: &Category) -> Result<(), CategoryRepositoryError> {
        let mut categories = self.categories.lock().unwrap();
        if categories.values().any(|c| c.name() == category.name()) {
            return Err(CategoryRepositoryError::DuplicateName);
        }
        categories.insert(category.id(), category.clone());
        Ok(())
    }

    async fn find_by_id(
        &self,
        id: CategoryId,
    ) -> Result<Option<Category>, CategoryRepositoryError> {
        Ok(self.categories.lock().unwrap().get(&id).cloned())
    }

    async fn find_by_name(
        &self,
        name: &CategoryName,
    ) -> Result<Option<Category>, CategoryRepositoryError> {
        Ok(self
            .categories
            .lock()
            .unwrap()
            .values()
            .find(|c| c.name() == name)
            .cloned())
    }

    async fn list_all(&self) -> Result<Vec<Category>, CategoryRepositoryError> {
        let mut all: Vec<Category> = self.categories.lock().unwrap().values().cloned().collect();
        all.sort_by(|a, b| {
            b.is_predefined()
                .cmp(&a.is_predefined())
                .then_with(|| a.name().as_str().cmp(b.name().as_str()))
        });
        Ok(all)
    }

    async fn update(&self, category: &Category) -> Result<(), CategoryRepositoryError> {
        let mut categories = self.categories.lock().unwrap();
        if !categories.contains_key(&category.id()) {
            return Err(CategoryRepositoryError::NotFound);
        }
        categories.insert(category.id(), category.clone());
        Ok(())
    }

    async fn delete(&self, id: CategoryId) -> Result<(), CategoryRepositoryError> {
        let mut categories = self.categories.lock().unwrap();
        if categories.remove(&id).is_none() {
            return Err(CategoryRepositoryError::NotFound);
        }
        Ok(())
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
    let store = InMemoryStore::new();
    let tx_repo = Arc::new(InMemoryTransactionRepository::new(store.clone()));
    let cat_repo = Arc::new(StubCategoryRepository::seeded());
    let metrics_repo = Arc::new(InMemoryMetricsRepository::new(
        store,
        cat_repo.clone() as Arc<dyn CategoryRepository>,
    ));
    let transaction_service = Arc::new(TransactionService::new(
        tx_repo,
        tokens.clone(),
        clock.clone(),
    ));
    let category_service = Arc::new(CategoryService::new(
        cat_repo.clone(),
        tokens.clone(),
        clock.clone(),
    ));
    let metrics_service = Arc::new(MetricsService::new(
        metrics_repo,
        cat_repo.clone() as Arc<dyn CategoryRepository>,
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

/// Creates a transaction through the API; returns its id.
async fn create_transaction(
    app: &Router,
    token: &str,
    date: &str,
    amount: f64,
    category_id: Option<&str>,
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

/// Seeds a typical month for the token's user:
/// - 2023-11-01 income 1000.00 (Salary)
/// - 2023-11-05 expense 10.00 (Food)
/// - 2023-11-20 expense 5.50 (Food)
/// - 2023-11-03 expense 7.25 (uncategorized)
/// - 2023-10-02 expense 3.00 (Transport)
async fn seed_month(app: &Router, token: &str) {
    create_transaction(app, token, "2023-11-01", 1000.0, Some(SALARY_ID), "income").await;
    create_transaction(app, token, "2023-11-05", 10.0, Some(FOOD_ID), "expense").await;
    create_transaction(app, token, "2023-11-20", 5.5, Some(FOOD_ID), "expense").await;
    create_transaction(app, token, "2023-11-03", 7.25, None, "expense").await;
    create_transaction(app, token, "2023-10-02", 3.0, Some(TRANSPORT_ID), "expense").await;
}

fn find_spending<'a>(list: &'a Value, category_id: &str) -> Option<&'a Value> {
    list.as_array()
        .expect("spending list must be a JSON array")
        .iter()
        .find(|c| c["category_id"].as_str() == Some(category_id))
}

// ------------------------------------------- auth (401) on every endpoint ----

#[tokio::test]
async fn all_metrics_endpoints_return_401_without_a_token() {
    let app = app();
    for uri in [
        "/metrics/spending-by-category",
        "/metrics/savings-rate",
        "/metrics/monthly-overview",
        "/metrics/category-trends?category_id=00000000-0000-0000-0000-000000000001",
    ] {
        let (status, body) = get(&app, uri, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri} must be 401");
        assert!(body["error"].is_string());
    }
}

#[tokio::test]
async fn all_metrics_endpoints_return_401_with_an_invalid_token() {
    let app = app();
    for uri in [
        "/metrics/spending-by-category",
        "/metrics/savings-rate",
        "/metrics/monthly-overview",
        "/metrics/category-trends?category_id=00000000-0000-0000-0000-000000000001",
    ] {
        let (status, _) = get(&app, uri, Some("not-a-jwt")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri} must be 401");
    }
}

// --------------------------------------- GET /metrics/spending-by-category ----

#[tokio::test]
async fn spending_by_category_returns_the_current_month_totals_by_default() {
    let app = app();
    let token = register(&app, "spending@example.com").await;
    seed_month(&app, &token).await;

    let (status, body) = get(&app, "/metrics/spending-by-category", Some(&token)).await;

    assert_eq!(status, StatusCode::OK);
    let list = body.as_array().expect("a JSON array");
    // Food and Salary have transactions in 2023-11 (uncategorized ones are
    // not a category, and Transport belongs to 2023-10). Biggest spending
    // (most negative total) comes first.
    assert_eq!(list.len(), 2);
    let food = find_spending(&body, FOOD_ID).expect("Food must be listed");
    assert_eq!(food["category_name"], "Food");
    assert_eq!(food["type"], "expense");
    assert_eq!(food["total_cents"], -1550);
    assert_eq!(food["total"], "-15.50");
    assert_eq!(food["transaction_count"], 2);
    let salary = find_spending(&body, SALARY_ID).expect("Salary must be listed");
    assert_eq!(salary["category_name"], "Salary");
    assert_eq!(salary["type"], "income");
    assert_eq!(salary["total_cents"], 100000);
    assert_eq!(
        list[0]["category_id"], FOOD_ID,
        "Food sorts first (most negative)"
    );
}

#[tokio::test]
async fn spending_by_category_with_an_explicit_month_returns_that_month() {
    let app = app();
    let token = register(&app, "month@example.com").await;
    seed_month(&app, &token).await;

    let (status, body) = get(
        &app,
        "/metrics/spending-by-category?month=2023-10",
        Some(&token),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let transport = find_spending(&body, TRANSPORT_ID).expect("Transport in 2023-10");
    assert_eq!(transport["total_cents"], -300);
    assert_eq!(transport["transaction_count"], 1);
    assert!(find_spending(&body, FOOD_ID).is_none());
}

#[tokio::test]
async fn spending_by_category_returns_an_empty_list_for_a_month_without_transactions() {
    let app = app();
    let token = register(&app, "empty@example.com").await;
    seed_month(&app, &token).await;

    let (status, body) = get(
        &app,
        "/metrics/spending-by-category?month=2023-05",
        Some(&token),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!([]));
}

#[tokio::test]
async fn spending_by_category_rejects_a_malformed_month_with_400() {
    let app = app();
    let token = register(&app, "bad-month@example.com").await;

    for uri in [
        "/metrics/spending-by-category?month=2023-13",
        "/metrics/spending-by-category?month=2023-00",
        "/metrics/spending-by-category?month=2023-1",
        "/metrics/spending-by-category?month=202311",
        "/metrics/spending-by-category?month=not-a-month",
    ] {
        let (status, body) = get(&app, uri, Some(&token)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri} must be 400");
        assert!(body["error"].is_string());
    }
}

#[tokio::test]
async fn spending_by_category_is_scoped_to_the_authenticated_user() {
    let app = app();
    let token_a = register(&app, "a@example.com").await;
    let token_b = register(&app, "b@example.com").await;
    seed_month(&app, &token_a).await;

    let (status, body) = get(&app, "/metrics/spending-by-category", Some(&token_b)).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!([]), "user B must not see user A's spending");
}

// ------------------------------------------- GET /metrics/savings-rate ----

#[tokio::test]
async fn savings_rate_returns_income_expenses_net_and_percent_for_the_month() {
    let app = app();
    let token = register(&app, "savings@example.com").await;
    seed_month(&app, &token).await;

    let (status, body) = get(&app, "/metrics/savings-rate", Some(&token)).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["month"], CURRENT_MONTH);
    assert_eq!(body["income_cents"], 100000);
    assert_eq!(body["income"], "1000.00");
    assert_eq!(body["expense_cents"], 2275); // 10.00 + 5.50 + 7.25 (uncategorized counts)
    assert_eq!(body["expenses"], "22.75");
    assert_eq!(body["net_cents"], 97725);
    assert_eq!(body["net"], "977.25");
    let percent = body["savings_rate_percent"].as_f64().expect("a percentage");
    assert!(
        (percent - 97.725).abs() < 0.01,
        "savings rate must be net/income*100, got {percent}"
    );
}

#[tokio::test]
async fn savings_rate_with_an_explicit_month_uses_that_month() {
    let app = app();
    let token = register(&app, "savings-month@example.com").await;
    seed_month(&app, &token).await;

    let (status, body) = get(&app, "/metrics/savings-rate?month=2023-10", Some(&token)).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["month"], "2023-10");
    assert_eq!(body["income_cents"], 0);
    assert_eq!(body["expense_cents"], 300);
    assert_eq!(body["net_cents"], -300);
    // No income: the percentage is undefined, not a misleading 0%.
    assert_eq!(body["savings_rate_percent"], Value::Null);
}

#[tokio::test]
async fn savings_rate_rejects_a_malformed_month_with_400() {
    let app = app();
    let token = register(&app, "savings-bad@example.com").await;
    let (status, _) = get(&app, "/metrics/savings-rate?month=11-2023", Some(&token)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn savings_rate_is_scoped_to_the_authenticated_user() {
    let app = app();
    let token_a = register(&app, "sa@example.com").await;
    let token_b = register(&app, "sb@example.com").await;
    seed_month(&app, &token_a).await;

    let (status, body) = get(&app, "/metrics/savings-rate", Some(&token_b)).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["income_cents"], 0);
    assert_eq!(body["expense_cents"], 0);
    assert_eq!(body["net_cents"], 0);
    assert_eq!(body["savings_rate_percent"], Value::Null);
}

// ---------------------------------------- GET /metrics/monthly-overview ----

#[tokio::test]
async fn monthly_overview_returns_income_expenses_net_and_count_for_the_month() {
    let app = app();
    let token = register(&app, "overview@example.com").await;
    seed_month(&app, &token).await;

    let (status, body) = get(&app, "/metrics/monthly-overview", Some(&token)).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["month"], CURRENT_MONTH);
    assert_eq!(body["income_cents"], 100000);
    assert_eq!(body["income"], "1000.00");
    assert_eq!(body["expense_cents"], 2275);
    assert_eq!(body["expenses"], "22.75");
    assert_eq!(body["net_cents"], 97725);
    assert_eq!(body["net"], "977.25");
    assert_eq!(body["transaction_count"], 4); // incl. the uncategorized one
}

#[tokio::test]
async fn monthly_overview_with_an_explicit_month_and_empty_month() {
    let app = app();
    let token = register(&app, "overview-month@example.com").await;
    seed_month(&app, &token).await;

    let (status, body) = get(
        &app,
        "/metrics/monthly-overview?month=2023-10",
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["month"], "2023-10");
    assert_eq!(body["expense_cents"], 300);
    assert_eq!(body["transaction_count"], 1);

    let (status, body) = get(
        &app,
        "/metrics/monthly-overview?month=2020-01",
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["income_cents"], 0);
    assert_eq!(body["expense_cents"], 0);
    assert_eq!(body["net_cents"], 0);
    assert_eq!(body["transaction_count"], 0);
}

#[tokio::test]
async fn monthly_overview_rejects_a_malformed_month_with_400() {
    let app = app();
    let token = register(&app, "overview-bad@example.com").await;
    let (status, _) = get(
        &app,
        "/metrics/monthly-overview?month=2023/11",
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn monthly_overview_is_scoped_to_the_authenticated_user() {
    let app = app();
    let token_a = register(&app, "oa@example.com").await;
    let token_b = register(&app, "ob@example.com").await;
    seed_month(&app, &token_a).await;

    let (status, body) = get(&app, "/metrics/monthly-overview", Some(&token_b)).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["transaction_count"], 0);
    assert_eq!(body["net_cents"], 0);
}

// ----------------------------------------- GET /metrics/category-trends ----

#[tokio::test]
async fn category_trends_returns_the_last_3_months_by_default() {
    let app = app();
    let token = register(&app, "trends@example.com").await;
    seed_month(&app, &token).await;

    let (status, body) = get(
        &app,
        &format!("/metrics/category-trends?category_id={FOOD_ID}"),
        Some(&token),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let list = body.as_array().expect("a JSON array");
    assert_eq!(list.len(), 3, "default months = 3");
    // Chronological order, ending at the current month; months without
    // transactions are zero-filled.
    assert_eq!(list[0]["month"], "2023-09");
    assert_eq!(list[0]["total_cents"], 0);
    assert_eq!(list[0]["transaction_count"], 0);
    assert_eq!(list[1]["month"], "2023-10");
    assert_eq!(list[1]["total_cents"], 0);
    assert_eq!(list[2]["month"], CURRENT_MONTH);
    assert_eq!(list[2]["total_cents"], -1550);
    assert_eq!(list[2]["total"], "-15.50");
    assert_eq!(list[2]["transaction_count"], 2);
}

#[tokio::test]
async fn category_trends_respects_the_months_and_month_parameters() {
    let app = app();
    let token = register(&app, "trends-n@example.com").await;
    seed_month(&app, &token).await;

    let (status, body) = get(
        &app,
        &format!("/metrics/category-trends?category_id={TRANSPORT_ID}&months=2&month=2023-11"),
        Some(&token),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let list = body.as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["month"], "2023-10");
    assert_eq!(list[0]["total_cents"], -300);
    assert_eq!(list[0]["transaction_count"], 1);
    assert_eq!(list[1]["month"], "2023-11");
    assert_eq!(list[1]["total_cents"], 0);
}

#[tokio::test]
async fn category_trends_with_a_malformed_category_id_is_400() {
    let app = app();
    let token = register(&app, "trends-bad-id@example.com").await;

    let (status, body) = get(
        &app,
        "/metrics/category-trends?category_id=not-a-uuid",
        Some(&token),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].is_string());
}

#[tokio::test]
async fn category_trends_with_an_unknown_category_id_is_404() {
    let app = app();
    let token = register(&app, "trends-unknown@example.com").await;
    let ghost = CategoryId::new().to_string();

    let (status, _) = get(
        &app,
        &format!("/metrics/category-trends?category_id={ghost}"),
        Some(&token),
    )
    .await;

    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn category_trends_with_a_missing_category_id_is_400() {
    let app = app();
    let token = register(&app, "trends-missing@example.com").await;

    let (status, _) = get(&app, "/metrics/category-trends", Some(&token)).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn category_trends_with_an_invalid_months_parameter_is_400() {
    let app = app();
    let token = register(&app, "trends-bad-months@example.com").await;

    for uri in [
        format!("/metrics/category-trends?category_id={FOOD_ID}&months=0"),
        format!("/metrics/category-trends?category_id={FOOD_ID}&months=1000"),
        format!("/metrics/category-trends?category_id={FOOD_ID}&months=abc"),
    ] {
        let (status, _) = get(&app, &uri, Some(&token)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri} must be 400");
    }
}

#[tokio::test]
async fn category_trends_is_scoped_to_the_authenticated_user() {
    let app = app();
    let token_a = register(&app, "ta@example.com").await;
    let token_b = register(&app, "tb@example.com").await;
    seed_month(&app, &token_a).await;

    let (status, body) = get(
        &app,
        &format!("/metrics/category-trends?category_id={FOOD_ID}"),
        Some(&token_b),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let list = body.as_array().unwrap();
    assert!(list.iter().all(|m| m["total_cents"] == 0));
}

// --------------------------- summaries follow transaction create/delete ----

#[tokio::test]
async fn deleting_a_transaction_updates_the_precomputed_summaries() {
    let app = app();
    let token = register(&app, "delete-tx@example.com").await;
    let food_tx =
        create_transaction(&app, &token, "2023-11-05", 10.0, Some(FOOD_ID), "expense").await;
    create_transaction(&app, &token, "2023-11-20", 5.5, Some(FOOD_ID), "expense").await;

    // Before the delete: Food = -15.50, 2 transactions.
    let (_, body) = get(&app, "/metrics/spending-by-category", Some(&token)).await;
    assert_eq!(find_spending(&body, FOOD_ID).unwrap()["total_cents"], -1550);
    let (_, body) = get(&app, "/metrics/monthly-overview", Some(&token)).await;
    assert_eq!(body["transaction_count"], 2);
    assert_eq!(body["expense_cents"], 1550);

    // Delete one transaction: the summary must move atomically with it.
    let (status, _) = delete(&app, &format!("/transactions/{food_tx}"), Some(&token)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (_, body) = get(&app, "/metrics/spending-by-category", Some(&token)).await;
    assert_eq!(find_spending(&body, FOOD_ID).unwrap()["total_cents"], -550);
    assert_eq!(
        find_spending(&body, FOOD_ID).unwrap()["transaction_count"],
        1
    );
    let (_, body) = get(&app, "/metrics/monthly-overview", Some(&token)).await;
    assert_eq!(body["transaction_count"], 1);
    assert_eq!(body["expense_cents"], 550);
    let (_, body) = get(&app, "/metrics/savings-rate", Some(&token)).await;
    assert_eq!(body["expense_cents"], 550);
    assert_eq!(body["net_cents"], -550);
}

#[tokio::test]
async fn deleting_the_last_transaction_of_a_category_removes_it_from_the_breakdown() {
    let app = app();
    let token = register(&app, "delete-last@example.com").await;
    let tx = create_transaction(&app, &token, "2023-11-05", 10.0, Some(FOOD_ID), "expense").await;

    let (status, _) = delete(&app, &format!("/transactions/{tx}"), Some(&token)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, body) = get(&app, "/metrics/spending-by-category", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!([]));
    let (_, body) = get(&app, "/metrics/monthly-overview", Some(&token)).await;
    assert_eq!(body["transaction_count"], 0);
}

#[tokio::test]
async fn deleting_an_unknown_or_foreign_transaction_is_404_and_keeps_summaries_intact() {
    let app = app();
    let token_a = register(&app, "da@example.com").await;
    let token_b = register(&app, "db@example.com").await;
    let tx = create_transaction(&app, &token_a, "2023-11-05", 10.0, Some(FOOD_ID), "expense").await;

    // No token -> 401.
    let (status, _) = delete(&app, &format!("/transactions/{tx}"), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // Malformed id -> 400.
    let (status, _) = delete(&app, "/transactions/not-a-uuid", Some(&token_a)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Another user's transaction -> 404 (and not deleted).
    let (status, _) = delete(&app, &format!("/transactions/{tx}"), Some(&token_b)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Unknown id -> 404.
    let ghost = fambank_backend::domain::transaction::TransactionId::new().to_string();
    let (status, _) = delete(&app, &format!("/transactions/{ghost}"), Some(&token_a)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The summary is unchanged.
    let (_, body) = get(&app, "/metrics/spending-by-category", Some(&token_a)).await;
    assert_eq!(find_spending(&body, FOOD_ID).unwrap()["total_cents"], -1000);
}

#[tokio::test]
async fn metrics_reflect_transactions_from_several_months_independently() {
    let app = app();
    let token = register(&app, "multi-month@example.com").await;
    create_transaction(&app, &token, "2023-11-05", 10.0, Some(FOOD_ID), "expense").await;
    create_transaction(&app, &token, "2023-10-05", 20.0, Some(FOOD_ID), "expense").await;
    create_transaction(&app, &token, "2023-09-05", 40.0, Some(FOOD_ID), "expense").await;

    let (status, body) = get(
        &app,
        &format!("/metrics/category-trends?category_id={FOOD_ID}&months=3"),
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let list = body.as_array().unwrap();
    let totals: Vec<i64> = list
        .iter()
        .map(|m| m["total_cents"].as_i64().unwrap())
        .collect();
    assert_eq!(totals, vec![-4000, -2000, -1000]);
    let months: Vec<&str> = list.iter().map(|m| m["month"].as_str().unwrap()).collect();
    assert_eq!(months, vec!["2023-09", "2023-10", CURRENT_MONTH]);
}

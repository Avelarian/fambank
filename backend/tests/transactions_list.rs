//! HTTP-level tests for `GET /transactions` served by
//! `adapters::http::app_router`: a caller with a valid JWT gets 200 and only
//! their own transactions, newest first; missing, malformed, wrongly-signed
//! or expired JWTs get 401.
//!
//! The tests wire the real auth service (in-memory users, argon2, HS256) and
//! a stub `TransactionRepository` whose `list_for_user` returns the caller's
//! transactions in *reverse insertion order*, so the tests prove the service
//! itself guarantees the newest-first ordering.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt;

use fambank_backend::adapters::http::app_router;
use fambank_backend::adapters::jwt::Hs256TokenIssuer;
use fambank_backend::adapters::memory::{EmptyMetricsRepository, InMemoryUserRepository};
use fambank_backend::adapters::password::Argon2PasswordHasher;
use fambank_backend::application::auth_service::AuthService;
use fambank_backend::application::category_service::CategoryService;
use fambank_backend::application::metrics_service::MetricsService;
use fambank_backend::application::transaction_service::TransactionService;
use fambank_backend::domain::category::{
    Category, CategoryId, CategoryName, CategoryRepository, CategoryRepositoryError, CategoryType,
};
use fambank_backend::domain::claims::Claims;
use fambank_backend::domain::transaction::{Transaction, TransactionId};
use fambank_backend::domain::user::{Email, UserId};
use fambank_backend::ports::{Clock, RepositoryError, TokenIssuer, TransactionRepository};

const NOW: u64 = 1_700_000_000;
const SECRET: &str = "transactions-list-test-secret";

struct FixedClock(u64);

impl Clock for FixedClock {
    fn now(&self) -> u64 {
        self.0
    }
}

/// Records every saved transaction; `list_for_user` hands them back in
/// reverse insertion order on purpose (see the module docs).
#[derive(Default)]
struct StubTransactionRepository {
    saved: Mutex<Vec<Transaction>>,
}

#[async_trait]
impl TransactionRepository for StubTransactionRepository {
    async fn save(&self, transaction: &Transaction) -> Result<(), RepositoryError> {
        self.saved.lock().unwrap().push(transaction.clone());
        Ok(())
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<Transaction>, RepositoryError> {
        let mut list: Vec<Transaction> = self
            .saved
            .lock()
            .unwrap()
            .iter()
            .filter(|t| t.user_id() == user_id)
            .cloned()
            .collect();
        list.reverse();
        Ok(list)
    }

    async fn delete(
        &self,
        _user_id: UserId,
        _transaction_id: TransactionId,
    ) -> Result<(), RepositoryError> {
        Err(RepositoryError::NotFound)
    }
}

/// Category stub that knows the two predefined categories the transaction
/// tests use (same fixed ids and names as the seed migration).
struct StubCategoryRepository;

#[async_trait]
impl CategoryRepository for StubCategoryRepository {
    async fn save(&self, _category: &Category) -> Result<(), CategoryRepositoryError> {
        Err(CategoryRepositoryError::Storage("unused stub".to_string()))
    }

    async fn find_by_id(
        &self,
        id: CategoryId,
    ) -> Result<Option<Category>, CategoryRepositoryError> {
        let category = match id.to_string().as_str() {
            FOOD_ID => Category::reconstitute(
                id,
                CategoryName::new("Food").unwrap(),
                CategoryType::Expense,
                true,
                0,
            ),
            SALARY_ID => Category::reconstitute(
                id,
                CategoryName::new("Salary").unwrap(),
                CategoryType::Income,
                true,
                0,
            ),
            _ => return Ok(None),
        };
        Ok(Some(category))
    }

    async fn find_by_name(
        &self,
        _name: &CategoryName,
    ) -> Result<Option<Category>, CategoryRepositoryError> {
        Ok(None)
    }

    async fn list_all(&self) -> Result<Vec<Category>, CategoryRepositoryError> {
        Ok(Vec::new())
    }

    async fn update(&self, _category: &Category) -> Result<(), CategoryRepositoryError> {
        Err(CategoryRepositoryError::NotFound)
    }

    async fn delete(&self, _id: CategoryId) -> Result<(), CategoryRepositoryError> {
        Err(CategoryRepositoryError::NotFound)
    }
}

fn app() -> Router {
    let tokens: Arc<Hs256TokenIssuer> = Arc::new(Hs256TokenIssuer::new(SECRET));
    let clock: Arc<FixedClock> = Arc::new(FixedClock(NOW));
    let auth = Arc::new(AuthService::new(
        Arc::new(InMemoryUserRepository::new()),
        Arc::new(Argon2PasswordHasher::new()),
        tokens.clone(),
        clock.clone(),
    ));
    let repo = Arc::new(StubTransactionRepository::default());
    let categories = Arc::new(StubCategoryRepository);
    let service = Arc::new(TransactionService::new(
        repo,
        categories.clone(),
        tokens.clone(),
        clock.clone(),
    ));
    let category_service = Arc::new(CategoryService::new(
        categories.clone(),
        tokens.clone(),
        clock.clone(),
    ));
    let metrics_service = Arc::new(MetricsService::new(
        Arc::new(EmptyMetricsRepository::new()),
        categories,
        tokens.clone(),
        clock.clone(),
    ));
    app_router(auth, service, category_service, metrics_service)
}

/// Registers a user through the real auth endpoint and returns (token, user id).
async fn register(app: &Router, email: &str) -> (String, String) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/auth/register")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"email": email, "password": "password123"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .expect("request must execute");
    assert_eq!(response.status(), StatusCode::CREATED);
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    (
        body["token"].as_str().unwrap().to_string(),
        body["user"]["id"].as_str().unwrap().to_string(),
    )
}

async fn create_transaction(app: &Router, token: &str, payload: Value) -> StatusCode {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/transactions")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .expect("request must execute");
    response.status()
}

async fn get_json(app: &Router, token: Option<&str>) -> (StatusCode, Value) {
    let mut builder = Request::builder().method("GET").uri("/transactions");
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .expect("request must execute");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

/// Predefined category ids seeded by the categories migration.
const FOOD_ID: &str = "00000000-0000-0000-0000-000000000001";
const SALARY_ID: &str = "00000000-0000-0000-0000-000000000009";

fn payload(date: &str, category_id: Option<&str>, amount: f64, transaction_type: &str) -> Value {
    json!({
        "amount": amount,
        "category_id": category_id,
        "note": format!("note for {}", category_id.unwrap_or("uncategorized")),
        "date": date,
        "type": transaction_type,
    })
}

// ---------------------------------------------------------- happy path (200) ----

#[tokio::test]
async fn get_returns_only_the_callers_transactions_newest_first() {
    let app = app();
    let (token_a, user_a) = register(&app, "a@example.com").await;
    let (token_b, user_b) = register(&app, "b@example.com").await;
    assert_ne!(user_a, user_b);

    // Created oldest -> newest, but the stub repo will hand them back reversed.
    assert_eq!(
        create_transaction(
            &app,
            &token_a,
            payload("2025-01-15", Some(FOOD_ID), 10.0, "expense")
        )
        .await,
        StatusCode::CREATED
    );
    assert_eq!(
        create_transaction(
            &app,
            &token_a,
            payload("2025-03-01", Some(SALARY_ID), 2500.0, "income")
        )
        .await,
        StatusCode::CREATED
    );
    assert_eq!(
        create_transaction(
            &app,
            &token_a,
            payload("2025-02-10", None, 900.0, "expense")
        )
        .await,
        StatusCode::CREATED
    );
    assert_eq!(
        create_transaction(
            &app,
            &token_b,
            payload("2025-03-05", Some(FOOD_ID), 1.0, "expense")
        )
        .await,
        StatusCode::CREATED
    );

    let (status, body) = get_json(&app, Some(&token_a)).await;
    assert_eq!(status, StatusCode::OK);
    let list = body.as_array().expect("response must be a JSON array");
    assert_eq!(list.len(), 3, "only the caller's own transactions");

    // Newest first.
    let dates: Vec<&str> = list.iter().map(|t| t["date"].as_str().unwrap()).collect();
    assert_eq!(dates, ["2025-03-01", "2025-02-10", "2025-01-15"]);

    // Every entry belongs to the caller and carries the full DTO shape.
    for entry in list {
        assert_eq!(entry["user_id"], user_a);
        assert_eq!(entry["id"].as_str().unwrap().len(), 36);
        assert!(entry["amount"].is_string());
        assert!(entry["amount_cents"].is_i64());
        assert!(entry["category_id"].is_string() || entry["category_id"].is_null());
        assert!(entry["category_name"].is_string() || entry["category_name"].is_null());
        assert!(entry["note"].is_string());
        assert!(entry["type"].is_string());
    }
    assert_eq!(list[0]["category_id"], SALARY_ID);
    assert_eq!(list[0]["category_name"], "Salary");
    assert_eq!(list[0]["type"], "income");
    assert_eq!(list[0]["amount"], "2500.00");
    assert_eq!(list[0]["amount_cents"], 250000);
    // The middle transaction was created without a category_id: null in the DTO.
    assert_eq!(list[1]["category_id"], Value::Null);
    assert_eq!(list[1]["category_name"], Value::Null);
    assert_eq!(list[1]["amount"], "-900.00");
    assert_eq!(list[1]["amount_cents"], -90000);
    assert_eq!(list[2]["category_id"], FOOD_ID);
    assert_eq!(list[2]["category_name"], "Food");

    // The other user sees only their own transaction.
    let (status, body) = get_json(&app, Some(&token_b)).await;
    assert_eq!(status, StatusCode::OK);
    let list = body.as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["user_id"], user_b);
    assert_eq!(list[0]["category_id"], FOOD_ID);
    assert_eq!(list[0]["category_name"], "Food");
}

#[tokio::test]
async fn get_with_no_transactions_returns_200_and_an_empty_list() {
    let app = app();
    let (token, _) = register(&app, "empty@example.com").await;

    let (status, body) = get_json(&app, Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!([]));
}

// ------------------------------------------------------------- auth (401) ----

#[tokio::test]
async fn missing_authorization_header_returns_401() {
    let app = app();
    let (status, body) = get_json(&app, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body["error"].is_string());
}

#[tokio::test]
async fn a_non_bearer_authorization_scheme_returns_401() {
    let app = app();
    let (token, _) = register(&app, "dad@example.com").await;

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/transactions")
                .header("authorization", format!("Token {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_garbage_token_returns_401() {
    let app = app();
    let (status, body) = get_json(&app, Some("not.a.jwt")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body["error"].is_string());
}

#[tokio::test]
async fn a_token_signed_with_a_different_secret_returns_401() {
    let app = app();
    let other = Hs256TokenIssuer::new("another-secret");
    let claims = Claims::for_user(
        UserId::new(),
        Email::new("dad@example.com").unwrap(),
        NOW,
        3600,
    );
    let forged = other.issue(&claims).unwrap();

    let (status, _) = get_json(&app, Some(&forged)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn an_expired_token_returns_401() {
    let app = app();
    let issuer = Hs256TokenIssuer::new(SECRET);
    let claims = Claims::for_user(
        UserId::new(),
        Email::new("dad@example.com").unwrap(),
        NOW - 200,
        100, // expired at NOW - 100
    );
    let expired = issuer.issue(&claims).unwrap();

    let (status, body) = get_json(&app, Some(&expired)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body["error"].is_string());
}

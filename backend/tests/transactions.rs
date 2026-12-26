//! HTTP-level tests for `POST /transactions` served by
//! `adapters::http::app_router`: a caller with a valid JWT can create a
//! transaction (201), missing/invalid/expired JWTs get 401, and invalid
//! payloads are rejected with 400.
//!
//! The tests wire the real auth service (in-memory users, argon2, HS256) and
//! a stub `TransactionRepository` that records what was persisted.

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
const SECRET: &str = "transactions-test-secret";

/// Predefined category ids seeded by the categories migration.
const FOOD_ID: &str = "00000000-0000-0000-0000-000000000001";
const SALARY_ID: &str = "00000000-0000-0000-0000-000000000009";

struct FixedClock(u64);

impl Clock for FixedClock {
    fn now(&self) -> u64 {
        self.0
    }
}

/// Records every saved transaction so tests can assert on what was persisted.
#[derive(Default)]
struct StubTransactionRepository {
    saved: Mutex<Vec<Transaction>>,
}

impl StubTransactionRepository {
    fn saved(&self) -> Vec<Transaction> {
        self.saved.lock().unwrap().clone()
    }
}

#[async_trait]
impl TransactionRepository for StubTransactionRepository {
    async fn save(&self, transaction: &Transaction) -> Result<(), RepositoryError> {
        self.saved.lock().unwrap().push(transaction.clone());
        Ok(())
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<Transaction>, RepositoryError> {
        Ok(self
            .saved
            .lock()
            .unwrap()
            .iter()
            .filter(|t| t.user_id() == user_id)
            .cloned()
            .collect())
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

fn app() -> (Router, Arc<StubTransactionRepository>) {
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
        repo.clone(),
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
    (
        app_router(auth, service, category_service, metrics_service),
        repo,
    )
}

async fn post_json(
    app: &Router,
    uri: &str,
    token: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json");
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(builder.body(Body::from(body.to_string())).unwrap())
        .await
        .expect("request must execute");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

async fn post_raw(app: &Router, uri: &str, token: Option<&str>, body: &str) -> StatusCode {
    let mut builder = Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json");
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(builder.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    response.status()
}

/// Registers a user through the real auth endpoint and returns (token, user id).
async fn register(app: &Router, email: &str) -> (String, String) {
    let (status, body) = post_json(
        app,
        "/auth/register",
        None,
        json!({"email": email, "password": "password123"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let token = body["token"].as_str().unwrap().to_string();
    let user_id = body["user"]["id"].as_str().unwrap().to_string();
    (token, user_id)
}

fn valid_payload() -> Value {
    json!({
        "amount": 12.34,
        "category_id": FOOD_ID,
        "note": "weekly shop",
        "date": "2025-03-01",
        "type": "expense",
    })
}

// ------------------------------------------------------- happy path (201) ----

#[tokio::test]
async fn create_expense_with_a_valid_jwt_returns_201_and_persists_it() {
    let (app, repo) = app();
    let (token, user_id) = register(&app, "dad@example.com").await;

    let (status, body) = post_json(&app, "/transactions", Some(&token), valid_payload()).await;

    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["user_id"], user_id);
    assert_eq!(body["type"], "expense");
    assert_eq!(body["amount"], "-12.34");
    assert_eq!(body["amount_cents"], -1234);
    assert_eq!(body["category_id"], FOOD_ID);
    assert_eq!(body["category_name"], "Food");
    assert_eq!(body["note"], "weekly shop");
    assert_eq!(body["date"], "2025-03-01");
    assert_eq!(body["id"].as_str().unwrap().len(), 36);

    // The transaction was persisted, owned by the token subject, signed.
    let saved = repo.saved();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].user_id().to_string(), user_id);
    assert_eq!(saved[0].amount().to_cents(), -1234);
    assert_eq!(
        saved[0].category_id(),
        Some(CategoryId::from_str(FOOD_ID).unwrap())
    );
    assert_eq!(saved[0].id().to_string(), body["id"].as_str().unwrap());
}

#[tokio::test]
async fn create_income_returns_a_positive_amount() {
    let (app, repo) = app();
    let (token, _) = register(&app, "mom@example.com").await;

    let mut payload = valid_payload();
    payload["amount"] = json!(5);
    payload["type"] = json!("income");
    payload["category_id"] = json!(SALARY_ID);
    payload["note"] = json!("");

    let (status, body) = post_json(&app, "/transactions", Some(&token), payload).await;

    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["type"], "income");
    assert_eq!(body["amount"], "5.00");
    assert_eq!(body["amount_cents"], 500);
    assert_eq!(body["category_id"], SALARY_ID);
    assert_eq!(body["category_name"], "Salary");
    assert_eq!(body["note"], "");
    assert_eq!(repo.saved()[0].amount().to_cents(), 500);
}

#[tokio::test]
async fn a_null_category_id_creates_an_uncategorized_transaction() {
    let (app, repo) = app();
    let (token, _) = register(&app, "dad@example.com").await;

    let mut payload = valid_payload();
    payload["category_id"] = Value::Null;

    let (status, body) = post_json(&app, "/transactions", Some(&token), payload).await;

    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["category_id"], Value::Null);
    assert_eq!(body["category_name"], Value::Null);
    assert_eq!(repo.saved()[0].category_id(), None);
}

#[tokio::test]
async fn an_omitted_category_id_creates_an_uncategorized_transaction() {
    let (app, repo) = app();
    let (token, _) = register(&app, "mom@example.com").await;

    let mut payload = valid_payload();
    payload.as_object_mut().unwrap().remove("category_id");

    let (status, body) = post_json(&app, "/transactions", Some(&token), payload).await;

    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["category_id"], Value::Null);
    assert_eq!(body["category_name"], Value::Null);
    assert_eq!(repo.saved()[0].category_id(), None);
}

#[tokio::test]
async fn the_note_field_may_be_omitted() {
    let (app, _) = app();
    let (token, _) = register(&app, "mom@example.com").await;

    let mut payload = valid_payload();
    payload.as_object_mut().unwrap().remove("note");

    let (status, body) = post_json(&app, "/transactions", Some(&token), payload).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["note"], "");
}

#[tokio::test]
async fn transactions_are_owned_by_the_token_subject_not_the_payload() {
    let (app, repo) = app();
    let (token_a, user_a) = register(&app, "a@example.com").await;
    let (_token_b, user_b) = register(&app, "b@example.com").await;
    assert_ne!(user_a, user_b);

    let mut payload = valid_payload();
    payload["user_id"] = json!(user_b); // must be ignored
    let (status, body) = post_json(&app, "/transactions", Some(&token_a), payload).await;

    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["user_id"], user_a);
    assert_eq!(repo.saved()[0].user_id().to_string(), user_a);
}

// ------------------------------------------------------------- auth (401) ----

#[tokio::test]
async fn missing_authorization_header_returns_401() {
    let (app, repo) = app();
    let (status, body) = post_json(&app, "/transactions", None, valid_payload()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body["error"].is_string());
    assert!(repo.saved().is_empty());
}

#[tokio::test]
async fn a_non_bearer_authorization_scheme_returns_401() {
    let (app, _) = app();
    let (token, _) = register(&app, "dad@example.com").await;

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/transactions")
                .header("content-type", "application/json")
                .header("authorization", format!("Token {token}"))
                .body(Body::from(valid_payload().to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn an_empty_bearer_token_returns_401() {
    let (app, _) = app();
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/transactions")
                .header("content-type", "application/json")
                .header("authorization", "Bearer ")
                .body(Body::from(valid_payload().to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_garbage_token_returns_401() {
    let (app, repo) = app();
    let (status, _) = post_json(&app, "/transactions", Some("not.a.jwt"), valid_payload()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(repo.saved().is_empty());
}

#[tokio::test]
async fn a_token_signed_with_a_different_secret_returns_401() {
    let (app, _) = app();
    let other = Hs256TokenIssuer::new("another-secret");
    let claims = Claims::for_user(
        UserId::new(),
        Email::new("dad@example.com").unwrap(),
        NOW,
        3600,
    );
    let forged = other.issue(&claims).unwrap();

    let (status, _) = post_json(&app, "/transactions", Some(&forged), valid_payload()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn an_expired_token_returns_401() {
    let (app, repo) = app();
    let issuer = Hs256TokenIssuer::new(SECRET);
    let claims = Claims::for_user(
        UserId::new(),
        Email::new("dad@example.com").unwrap(),
        NOW - 200,
        100, // expired at NOW - 100
    );
    let expired = issuer.issue(&claims).unwrap();

    let (status, body) = post_json(&app, "/transactions", Some(&expired), valid_payload()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body["error"].is_string());
    assert!(repo.saved().is_empty());
}

#[tokio::test]
async fn auth_is_checked_before_the_body_is_parsed() {
    let (app, _) = app();
    // No token + garbage body: still 401, not a 4xx body error.
    let status = post_raw(&app, "/transactions", None, "{not json").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

// -------------------------------------------------- invalid payloads (400) ----

#[tokio::test]
async fn a_zero_amount_is_rejected_with_400() {
    let (app, repo) = app();
    let (token, _) = register(&app, "dad@example.com").await;
    let mut payload = valid_payload();
    payload["amount"] = json!(0);
    let (status, body) = post_json(&app, "/transactions", Some(&token), payload).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].is_string());
    assert!(repo.saved().is_empty());
}

#[tokio::test]
async fn a_negative_amount_is_rejected_with_400() {
    let (app, _) = app();
    let (token, _) = register(&app, "dad@example.com").await;
    let mut payload = valid_payload();
    payload["amount"] = json!(-12.34);
    let (status, _) = post_json(&app, "/transactions", Some(&token), payload).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_amount_with_more_than_two_decimals_is_rejected_with_400() {
    let (app, _) = app();
    let (token, _) = register(&app, "dad@example.com").await;
    let mut payload = valid_payload();
    payload["amount"] = json!(1.005);
    let (status, _) = post_json(&app, "/transactions", Some(&token), payload).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_unknown_transaction_type_is_rejected_with_400() {
    let (app, repo) = app();
    let (token, _) = register(&app, "dad@example.com").await;
    let mut payload = valid_payload();
    payload["type"] = json!("transfer");
    let (status, body) = post_json(&app, "/transactions", Some(&token), payload).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("type"));
    assert!(repo.saved().is_empty());
}

#[tokio::test]
async fn an_invalid_date_is_rejected_with_400() {
    let (app, repo) = app();
    let (token, _) = register(&app, "dad@example.com").await;
    for bad_date in ["not-a-date", "2025-13-40", "01/03/2025", "2025-3-1"] {
        let mut payload = valid_payload();
        payload["date"] = json!(bad_date);
        let (status, body) = post_json(&app, "/transactions", Some(&token), payload).await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "date {bad_date} must be rejected"
        );
        assert!(body["error"].is_string());
    }
    assert!(repo.saved().is_empty());
}

#[tokio::test]
async fn a_malformed_category_id_is_rejected_with_400() {
    let (app, repo) = app();
    let (token, _) = register(&app, "dad@example.com").await;
    let mut payload = valid_payload();
    payload["category_id"] = json!("not-a-uuid");
    let (status, body) = post_json(&app, "/transactions", Some(&token), payload).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("category_id"));
    assert!(repo.saved().is_empty());
}

#[tokio::test]
async fn a_too_long_note_is_rejected_with_400() {
    let (app, _) = app();
    let (token, _) = register(&app, "dad@example.com").await;
    let mut payload = valid_payload();
    payload["note"] = json!("n".repeat(501));
    let (status, _) = post_json(&app, "/transactions", Some(&token), payload).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn malformed_json_is_rejected_with_400() {
    let (app, _) = app();
    let (token, _) = register(&app, "dad@example.com").await;
    let status = post_raw(&app, "/transactions", Some(&token), "{not json").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_missing_required_field_is_rejected_with_400() {
    let (app, repo) = app();
    let (token, _) = register(&app, "dad@example.com").await;
    for missing in ["amount", "date", "type"] {
        let mut payload = valid_payload();
        payload.as_object_mut().unwrap().remove(missing);
        let (status, _) = post_json(&app, "/transactions", Some(&token), payload).await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "missing {missing} must be rejected"
        );
    }
    assert!(repo.saved().is_empty());
}

// ---------------------------------------------------------------- routing ----

#[tokio::test]
async fn get_on_transactions_is_routed_and_requires_a_bearer_token() {
    let (app, _) = app();
    let response = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/transactions")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    // GET /transactions exists now (covered in tests/transactions_list.rs);
    // without a token it must be 401, not 405.
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

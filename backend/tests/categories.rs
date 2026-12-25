//! HTTP-level tests for the category management endpoints served by
//! `adapters::http::app_router` (spec 002, ticket T3):
//!
//! - `GET /categories` — 200 + all categories (predefined + custom),
//! - `POST /categories` — 201 + the created custom category, 409 on a
//!   duplicate name, 400 on an invalid payload,
//! - `PUT /categories/{id}` — 200 + the renamed category (transactions keep
//!   referencing it via the FK, so they "show" the new name), 404 on an
//!   unknown id, 409 on a duplicate name, 400 on a malformed id/payload,
//! - `DELETE /categories/{id}` — 204 when unreferenced, 409 when transactions
//!   reference it, 404 on an unknown id, 400 on a malformed id,
//! - every endpoint returns 401 without a valid bearer JWT.
//!
//! The tests wire the real auth service (in-memory users, argon2, HS256) plus
//! a stub `TransactionRepository` and an in-memory `CategoryRepository`
//! seeded with the 9 predefined categories. The in-memory category repo
//! enforces the "referenced by transactions" delete block exactly like the
//! Postgres `ON DELETE RESTRICT` foreign key does, by looking at the shared
//! transaction store.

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
use fambank_backend::adapters::memory::{EmptyMetricsRepository, InMemoryUserRepository};
use fambank_backend::adapters::password::Argon2PasswordHasher;
use fambank_backend::application::auth_service::AuthService;
use fambank_backend::application::category_service::CategoryService;
use fambank_backend::application::metrics_service::MetricsService;
use fambank_backend::application::transaction_service::TransactionService;
use fambank_backend::domain::category::{
    Category, CategoryId, CategoryName, CategoryRepository, CategoryRepositoryError, CategoryType,
};
use fambank_backend::domain::transaction::{Transaction, TransactionId};
use fambank_backend::domain::user::UserId;
use fambank_backend::ports::{Clock, RepositoryError, TransactionRepository};

const NOW: u64 = 1_700_000_000;
const SECRET: &str = "categories-test-secret";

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

// ------------------------------------------------------------- stub repos ----

/// Records every saved transaction. The store is shared with the category
/// stub so `delete` can enforce the FK `ON DELETE RESTRICT` semantics.
#[derive(Default)]
struct StubTransactionRepository {
    saved: Arc<Mutex<Vec<Transaction>>>,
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
        user_id: UserId,
        transaction_id: TransactionId,
    ) -> Result<(), RepositoryError> {
        let mut saved = self.saved.lock().unwrap();
        let Some(index) = saved
            .iter()
            .position(|t| t.id() == transaction_id && t.user_id() == user_id)
        else {
            return Err(RepositoryError::NotFound);
        };
        saved.remove(index);
        Ok(())
    }
}

/// In-memory [`CategoryRepository`], seeded with the 9 predefined categories
/// (same fixed ids as the migration) and sharing the transaction store.
struct StubCategoryRepository {
    categories: Mutex<HashMap<CategoryId, Category>>,
    saved_transactions: Arc<Mutex<Vec<Transaction>>>,
}

impl StubCategoryRepository {
    fn seeded(saved_transactions: Arc<Mutex<Vec<Transaction>>>) -> Self {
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
            saved_transactions,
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
        // Same ordering as the Postgres repo: predefined first, then by name.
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
        if categories
            .values()
            .any(|c| c.id() != category.id() && c.name() == category.name())
        {
            return Err(CategoryRepositoryError::DuplicateName);
        }
        categories.insert(category.id(), category.clone());
        Ok(())
    }

    async fn delete(&self, id: CategoryId) -> Result<(), CategoryRepositoryError> {
        let mut categories = self.categories.lock().unwrap();
        if !categories.contains_key(&id) {
            return Err(CategoryRepositoryError::NotFound);
        }
        // Mirror the `transactions.category_id ... ON DELETE RESTRICT` FK.
        let referenced = self
            .saved_transactions
            .lock()
            .unwrap()
            .iter()
            .any(|t| t.category_id() == Some(id));
        if referenced {
            return Err(CategoryRepositoryError::ReferencedByTransactions);
        }
        categories.remove(&id);
        Ok(())
    }
}

// ------------------------------------------------------------------- app ----

fn app() -> (Router, Arc<StubCategoryRepository>) {
    let tokens: Arc<Hs256TokenIssuer> = Arc::new(Hs256TokenIssuer::new(SECRET));
    let clock: Arc<FixedClock> = Arc::new(FixedClock(NOW));
    let auth = Arc::new(AuthService::new(
        Arc::new(InMemoryUserRepository::new()),
        Arc::new(Argon2PasswordHasher::new()),
        tokens.clone(),
        clock.clone(),
    ));
    let tx_repo = Arc::new(StubTransactionRepository::default());
    let cat_repo = Arc::new(StubCategoryRepository::seeded(tx_repo.saved.clone()));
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
        Arc::new(EmptyMetricsRepository::new()),
        cat_repo.clone(),
        tokens.clone(),
        clock.clone(),
    ));
    (
        app_router(auth, transaction_service, category_service, metrics_service),
        cat_repo,
    )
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

async fn put(app: &Router, uri: &str, token: Option<&str>, body: Value) -> (StatusCode, Value) {
    request(app, "PUT", uri, token, Some(body)).await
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

/// Creates a custom category through the API and returns its id.
async fn create_category(app: &Router, token: &str, name: &str, category_type: &str) -> String {
    let (status, body) = post(
        app,
        "/categories",
        Some(token),
        json!({"name": name, "type": category_type}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "setup create failed: {body}");
    body["id"].as_str().unwrap().to_string()
}

/// Creates a transaction referencing `category_id` through the API.
async fn create_transaction(app: &Router, token: &str, category_id: &str) {
    let (status, body) = post(
        app,
        "/transactions",
        Some(token),
        json!({
            "amount": 10.0,
            "category_id": category_id,
            "note": "",
            "date": "2025-03-01",
            "type": "expense",
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "setup transaction failed: {body}"
    );
}

fn find_category<'a>(list: &'a Value, id: &str) -> Option<&'a Value> {
    list.as_array()
        .expect("category list must be a JSON array")
        .iter()
        .find(|c| c["id"].as_str() == Some(id))
}

// ------------------------------------------------------------- GET /categories

#[tokio::test]
async fn get_categories_without_a_token_is_401() {
    let (app, _) = app();
    let (status, _) = get(&app, "/categories", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn get_categories_with_an_invalid_token_is_401() {
    let (app, _) = app();
    let (status, _) = get(&app, "/categories", Some("not-a-jwt")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn get_categories_returns_the_predefined_categories_with_200() {
    let (app, _) = app();
    let token = register(&app, "list@example.com").await;

    let (status, body) = get(&app, "/categories", Some(&token)).await;

    assert_eq!(status, StatusCode::OK);
    let list = body.as_array().expect("a JSON array of categories");
    assert_eq!(list.len(), 9, "the 9 seeded predefined categories");
    let food = find_category(&body, FOOD_ID).expect("Food must be listed");
    assert_eq!(food["name"], "Food");
    assert_eq!(food["type"], "expense");
    assert_eq!(food["is_predefined"], true);
    let salary = find_category(&body, SALARY_ID).expect("Salary must be listed");
    assert_eq!(salary["name"], "Salary");
    assert_eq!(salary["type"], "income");
    assert_eq!(salary["is_predefined"], true);
    // Predefined categories come first.
    assert!(list.iter().all(|c| c["is_predefined"] == true));
}

#[tokio::test]
async fn get_categories_lists_custom_categories_after_the_predefined_ones() {
    let (app, _) = app();
    let token = register(&app, "mixed@example.com").await;
    let custom_id = create_category(&app, &token, "Gifts", "expense").await;

    let (status, body) = get(&app, "/categories", Some(&token)).await;

    assert_eq!(status, StatusCode::OK);
    let list = body.as_array().unwrap();
    assert_eq!(list.len(), 10);
    assert!(list.iter().take(9).all(|c| c["is_predefined"] == true));
    let custom = find_category(&body, &custom_id).expect("the custom category");
    assert_eq!(custom["name"], "Gifts");
    assert_eq!(custom["is_predefined"], false);
}

// ------------------------------------------------------------ POST /categories

#[tokio::test]
async fn post_categories_without_a_token_is_401() {
    let (app, _) = app();
    let (status, _) = post(
        &app,
        "/categories",
        None,
        json!({"name": "Gifts", "type": "expense"}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn post_categories_creates_a_custom_category_with_201() {
    let (app, _) = app();
    let token = register(&app, "create@example.com").await;

    let (status, body) = post(
        &app,
        "/categories",
        Some(&token),
        json!({"name": "Gifts", "type": "expense"}),
    )
    .await;

    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["name"], "Gifts");
    assert_eq!(body["type"], "expense");
    assert_eq!(body["is_predefined"], false);
    assert_eq!(body["created_at"], NOW);
    assert_eq!(body["id"].as_str().unwrap().len(), 36);

    // It shows up in the list.
    let (status, list) = get(&app, "/categories", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(find_category(&list, body["id"].as_str().unwrap()).is_some());
}

#[tokio::test]
async fn post_categories_accepts_an_income_type() {
    let (app, _) = app();
    let token = register(&app, "income@example.com").await;

    let (status, body) = post(
        &app,
        "/categories",
        Some(&token),
        json!({"name": "Freelance", "type": "income"}),
    )
    .await;

    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["type"], "income");
}

#[tokio::test]
async fn post_categories_with_a_duplicate_name_is_409() {
    let (app, _) = app();
    let token = register(&app, "dupe@example.com").await;
    create_category(&app, &token, "Gifts", "expense").await;

    // Same name, same type.
    let (status, _) = post(
        &app,
        "/categories",
        Some(&token),
        json!({"name": "Gifts", "type": "expense"}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Same name, different type is still a conflict.
    let (status, _) = post(
        &app,
        "/categories",
        Some(&token),
        json!({"name": "Gifts", "type": "income"}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn post_categories_with_a_predefined_name_is_409() {
    let (app, _) = app();
    let token = register(&app, "clash@example.com").await;

    let (status, _) = post(
        &app,
        "/categories",
        Some(&token),
        json!({"name": "Food", "type": "expense"}),
    )
    .await;

    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn post_categories_with_an_invalid_payload_is_400() {
    let (app, _) = app();
    let token = register(&app, "invalid@example.com").await;

    for body in [
        json!({"name": "", "type": "expense"}), // empty name
        json!({"name": "x".repeat(65), "type": "expense"}), // too long
        json!({"name": "Gifts", "type": "transfer"}), // bad type
        json!({"name": "Gifts"}),               // missing type
        json!({"type": "expense"}),             // missing name
    ] {
        let (status, _) = post(&app, "/categories", Some(&token), body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    // Malformed JSON body.
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/categories")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from("{not json"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

// ----------------------------------------------------- PUT /categories/{id}

#[tokio::test]
async fn put_categories_without_a_token_is_401() {
    let (app, _) = app();
    let (status, _) = put(
        &app,
        &format!("/categories/{FOOD_ID}"),
        None,
        json!({"name": "X"}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn put_categories_renames_a_category_with_200() {
    let (app, _) = app();
    let token = register(&app, "rename@example.com").await;
    let id = create_category(&app, &token, "Gifts", "expense").await;

    let (status, body) = put(
        &app,
        &format!("/categories/{id}"),
        Some(&token),
        json!({"name": "Presents"}),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["id"], id);
    assert_eq!(body["name"], "Presents");
    assert_eq!(body["type"], "expense");
    assert_eq!(body["is_predefined"], false);

    // The list shows the new name; the old name is gone.
    let (_, list) = get(&app, "/categories", Some(&token)).await;
    let renamed = find_category(&list, &id).expect("category still listed");
    assert_eq!(renamed["name"], "Presents");
    assert!(list
        .as_array()
        .unwrap()
        .iter()
        .all(|c| c["name"] != "Gifts"));
}

#[tokio::test]
async fn put_categories_can_rename_a_predefined_category() {
    let (app, _) = app();
    let token = register(&app, "rename-predefined@example.com").await;

    let (status, body) = put(
        &app,
        &format!("/categories/{TRANSPORT_ID}"),
        Some(&token),
        json!({"name": "Mobility"}),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["id"], TRANSPORT_ID);
    assert_eq!(body["name"], "Mobility");
    assert_eq!(body["is_predefined"], true);
}

#[tokio::test]
async fn renaming_a_category_keeps_transactions_referencing_it_via_the_fk() {
    let (app, _) = app();
    let token = register(&app, "fk@example.com").await;
    let id = create_category(&app, &token, "Gifts", "expense").await;
    create_transaction(&app, &token, &id).await;

    let (status, _) = put(
        &app,
        &format!("/categories/{id}"),
        Some(&token),
        json!({"name": "Presents"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // The transaction still references the same category id (FK, not string
    // matching), so it automatically "shows" the new name.
    let (status, transactions) = get(&app, "/transactions", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(transactions[0]["category_id"], id);

    let (_, categories) = get(&app, "/categories", Some(&token)).await;
    let renamed = find_category(&categories, &id).expect("category still listed");
    assert_eq!(renamed["name"], "Presents");
}

#[tokio::test]
async fn put_categories_with_an_unknown_id_is_404() {
    let (app, _) = app();
    let token = register(&app, "unknown@example.com").await;
    let ghost = CategoryId::new().to_string();

    let (status, _) = put(
        &app,
        &format!("/categories/{ghost}"),
        Some(&token),
        json!({"name": "Whatever"}),
    )
    .await;

    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn put_categories_with_a_malformed_id_is_400() {
    let (app, _) = app();
    let token = register(&app, "malformed@example.com").await;

    let (status, _) = put(
        &app,
        "/categories/not-a-uuid",
        Some(&token),
        json!({"name": "Whatever"}),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn put_categories_with_a_duplicate_name_is_409() {
    let (app, _) = app();
    let token = register(&app, "rename-dupe@example.com").await;
    let id = create_category(&app, &token, "Gifts", "expense").await;

    // Renaming to a predefined name conflicts.
    let (status, _) = put(
        &app,
        &format!("/categories/{id}"),
        Some(&token),
        json!({"name": "Food"}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // The name is unchanged afterwards.
    let (_, list) = get(&app, "/categories", Some(&token)).await;
    assert_eq!(find_category(&list, &id).unwrap()["name"], "Gifts");
}

#[tokio::test]
async fn put_categories_with_an_invalid_name_is_400() {
    let (app, _) = app();
    let token = register(&app, "rename-invalid@example.com").await;
    let id = create_category(&app, &token, "Gifts", "expense").await;

    for body in [
        json!({"name": ""}),
        json!({"name": "x".repeat(65)}),
        json!({}),
    ] {
        let (status, _) = put(&app, &format!("/categories/{id}"), Some(&token), body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}

// -------------------------------------------------- DELETE /categories/{id}

#[tokio::test]
async fn delete_categories_without_a_token_is_401() {
    let (app, _) = app();
    let (status, _) = delete(&app, &format!("/categories/{FOOD_ID}"), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn delete_an_unreferenced_category_returns_204_and_removes_it() {
    let (app, _) = app();
    let token = register(&app, "delete@example.com").await;
    let id = create_category(&app, &token, "Gifts", "expense").await;

    let (status, body) = delete(&app, &format!("/categories/{id}"), Some(&token)).await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(body, Value::Null, "204 responses have no body");

    let (_, list) = get(&app, "/categories", Some(&token)).await;
    assert!(find_category(&list, &id).is_none());

    // Deleting it again is a 404.
    let (status, _) = delete(&app, &format!("/categories/{id}"), Some(&token)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn delete_a_category_referenced_by_transactions_is_409() {
    let (app, _) = app();
    let token = register(&app, "referenced@example.com").await;
    let id = create_category(&app, &token, "Gifts", "expense").await;
    create_transaction(&app, &token, &id).await;

    let (status, body) = delete(&app, &format!("/categories/{id}"), Some(&token)).await;

    assert_eq!(status, StatusCode::CONFLICT);
    assert!(!body["error"].as_str().unwrap().is_empty());

    // The category is still there.
    let (_, list) = get(&app, "/categories", Some(&token)).await;
    assert!(find_category(&list, &id).is_some());
}

#[tokio::test]
async fn delete_a_predefined_category_referenced_by_transactions_is_409() {
    let (app, _) = app();
    let token = register(&app, "referenced-food@example.com").await;
    create_transaction(&app, &token, FOOD_ID).await;

    let (status, _) = delete(&app, &format!("/categories/{FOOD_ID}"), Some(&token)).await;

    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn delete_an_unreferenced_predefined_category_returns_204() {
    let (app, _) = app();
    let token = register(&app, "delete-food@example.com").await;

    let (status, _) = delete(&app, &format!("/categories/{FOOD_ID}"), Some(&token)).await;

    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, list) = get(&app, "/categories", Some(&token)).await;
    assert!(find_category(&list, FOOD_ID).is_none());
}

#[tokio::test]
async fn delete_categories_with_an_unknown_id_is_404() {
    let (app, _) = app();
    let token = register(&app, "delete-unknown@example.com").await;
    let ghost = CategoryId::new().to_string();

    let (status, _) = delete(&app, &format!("/categories/{ghost}"), Some(&token)).await;

    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn delete_categories_with_a_malformed_id_is_400() {
    let (app, _) = app();
    let token = register(&app, "delete-malformed@example.com").await;

    let (status, _) = delete(&app, "/categories/not-a-uuid", Some(&token)).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
}

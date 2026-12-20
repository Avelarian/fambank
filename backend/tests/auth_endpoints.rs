//! HTTP-level tests for the auth gateway endpoints
//! (`POST /auth/register`, `POST /auth/login`) served by
//! `adapters::http::auth_router` over an in-memory user repository with the
//! real argon2 hasher and HS256 token issuer.

use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt;

use fambank_backend::adapters::http::auth_router;
use fambank_backend::adapters::jwt::Hs256TokenIssuer;
use fambank_backend::adapters::memory::InMemoryUserRepository;
use fambank_backend::adapters::password::Argon2PasswordHasher;
use fambank_backend::application::auth_service::{AuthService, DEFAULT_TOKEN_TTL_SECONDS};
use fambank_backend::ports::{Clock, TokenIssuer};

const NOW: u64 = 1_700_000_000;
const SECRET: &str = "endpoint-test-secret";

struct FixedClock(u64);

impl Clock for FixedClock {
    fn now(&self) -> u64 {
        self.0
    }
}

fn app() -> Router {
    let auth = Arc::new(AuthService::new(
        Arc::new(InMemoryUserRepository::new()),
        Arc::new(Argon2PasswordHasher::new()),
        Arc::new(Hs256TokenIssuer::new(SECRET)),
        Arc::new(FixedClock(NOW)),
    ));
    auth_router(auth)
}

async fn post_json(app: &Router, uri: &str, body: Value) -> (StatusCode, Value) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .expect("request must execute");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

async fn post_raw(app: &Router, uri: &str, body: &str) -> StatusCode {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    response.status()
}

// --------------------------------------------------------------- register ----

#[tokio::test]
async fn register_returns_201_with_a_bearer_token_and_the_user() {
    let app = app();
    let (status, body) = post_json(
        &app,
        "/auth/register",
        json!({"email": "dad@example.com", "password": "password123"}),
    )
    .await;

    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["token_type"], "Bearer");
    assert_eq!(body["user"]["email"], "dad@example.com");
    assert!(body["user"]["id"].as_str().unwrap().len() == 36);
    assert_eq!(body["expires_at"], NOW + DEFAULT_TOKEN_TTL_SECONDS);

    // The returned token must be a real, verifiable JWT for this user.
    let token = body["token"].as_str().unwrap();
    assert_eq!(token.split('.').count(), 3);
    let issuer = Hs256TokenIssuer::new(SECRET);
    let claims = issuer.verify(token, NOW).expect("token must verify");
    assert_eq!(claims.email().as_str(), "dad@example.com");
    assert_eq!(
        claims.sub().to_string(),
        body["user"]["id"].as_str().unwrap()
    );
}

#[tokio::test]
async fn register_with_a_duplicate_email_returns_409() {
    let app = app();
    let body = json!({"email": "mom@example.com", "password": "password123"});
    let (status, _) = post_json(&app, "/auth/register", body.clone()).await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, body) = post_json(&app, "/auth/register", body).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body["error"].as_str().unwrap().contains("email"));
}

#[tokio::test]
async fn register_with_an_invalid_email_returns_400() {
    let app = app();
    let (status, body) = post_json(
        &app,
        "/auth/register",
        json!({"email": "not-an-email", "password": "password123"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].is_string());
}

#[tokio::test]
async fn register_with_a_too_short_password_returns_400() {
    let app = app();
    let (status, body) = post_json(
        &app,
        "/auth/register",
        json!({"email": "mom@example.com", "password": "short"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("password"));
}

#[tokio::test]
async fn register_with_malformed_json_is_a_client_error() {
    let app = app();
    let status = post_raw(&app, "/auth/register", "{not json").await;
    assert!(
        status == StatusCode::BAD_REQUEST || status == StatusCode::UNPROCESSABLE_ENTITY,
        "malformed JSON must be a 4xx, got {status}"
    );
}

// ------------------------------------------------------------------ login ----

#[tokio::test]
async fn login_returns_200_with_a_token() {
    let app = app();
    post_json(
        &app,
        "/auth/register",
        json!({"email": "mom@example.com", "password": "password123"}),
    )
    .await;

    let (status, body) = post_json(
        &app,
        "/auth/login",
        json!({"email": "mom@example.com", "password": "password123"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["token_type"], "Bearer");
    assert_eq!(body["user"]["email"], "mom@example.com");
    let issuer = Hs256TokenIssuer::new(SECRET);
    assert!(issuer.verify(body["token"].as_str().unwrap(), NOW).is_ok());
}

#[tokio::test]
async fn login_with_a_wrong_password_returns_401() {
    let app = app();
    post_json(
        &app,
        "/auth/register",
        json!({"email": "mom@example.com", "password": "password123"}),
    )
    .await;

    let (status, body) = post_json(
        &app,
        "/auth/login",
        json!({"email": "mom@example.com", "password": "wrong-password"}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body["error"].is_string());
}

#[tokio::test]
async fn login_with_an_unknown_email_returns_the_same_401_as_a_wrong_password() {
    let app = app();
    post_json(
        &app,
        "/auth/register",
        json!({"email": "mom@example.com", "password": "password123"}),
    )
    .await;

    let (status_wrong_pw, body_wrong_pw) = post_json(
        &app,
        "/auth/login",
        json!({"email": "mom@example.com", "password": "wrong-password"}),
    )
    .await;
    let (status_unknown, body_unknown) = post_json(
        &app,
        "/auth/login",
        json!({"email": "ghost@example.com", "password": "password123"}),
    )
    .await;

    // Both must be 401 with an identical body so the endpoint does not leak
    // whether an email is registered.
    assert_eq!(status_wrong_pw, StatusCode::UNAUTHORIZED);
    assert_eq!(status_unknown, StatusCode::UNAUTHORIZED);
    assert_eq!(body_wrong_pw["error"], body_unknown["error"]);
}

// ----------------------------------------------------------------- routing ----

#[tokio::test]
async fn get_on_a_post_endpoint_is_405() {
    let app = app();
    let response = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/auth/login")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
}

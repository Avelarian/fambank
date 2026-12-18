//! Tests for the auth application service (`application::auth_service::AuthService`):
//! register/login orchestration over the `UserRepository`, `PasswordHasher`,
//! `TokenIssuer` and `Clock` ports, using in-memory fakes.

use std::str::FromStr;
use std::sync::Arc;

use fambank_backend::adapters::jwt::Hs256TokenIssuer;
use fambank_backend::adapters::memory::InMemoryUserRepository;
use fambank_backend::adapters::password::Argon2PasswordHasher;
use fambank_backend::application::auth_service::{
    AuthError, AuthService, LoginRequest, RegisterRequest, DEFAULT_TOKEN_TTL_SECONDS,
};
use fambank_backend::domain::claims::Claims;
use fambank_backend::domain::user::{Email, PasswordHash, UserId};
use fambank_backend::ports::{
    Clock, PasswordHasher, PasswordHashingError, TokenError, TokenIssuer, UserRepository,
};

const NOW: u64 = 1_700_000_000;

// ------------------------------------------------------------------ fakes ----

struct FixedClock(u64);

impl Clock for FixedClock {
    fn now(&self) -> u64 {
        self.0
    }
}

/// Deterministic fake hasher: `fake$<password>`. Lets the service tests
/// assert exactly what got stored without paying for real hashing.
struct FakeHasher;

impl PasswordHasher for FakeHasher {
    fn hash(&self, password: &str) -> Result<PasswordHash, PasswordHashingError> {
        PasswordHash::new(format!("fake${password}"))
            .map_err(|e| PasswordHashingError::HashingFailed(e.to_string()))
    }

    fn verify(&self, password: &str, hash: &PasswordHash) -> Result<bool, PasswordHashingError> {
        Ok(hash.as_str() == format!("fake${password}"))
    }
}

/// Deterministic fake token issuer: `tok|<sub>|<email>|<iat>|<exp>`.
struct FakeTokens;

impl TokenIssuer for FakeTokens {
    fn issue(&self, claims: &Claims) -> Result<String, TokenError> {
        Ok(format!(
            "tok|{}|{}|{}|{}",
            claims.sub(),
            claims.email(),
            claims.issued_at(),
            claims.expires_at()
        ))
    }

    fn verify(&self, token: &str, now: u64) -> Result<Claims, TokenError> {
        let parts: Vec<&str> = token.split('|').collect();
        if parts.len() != 5 || parts[0] != "tok" {
            return Err(TokenError::Invalid);
        }
        let sub = UserId::from_str(parts[1]).map_err(|_| TokenError::Invalid)?;
        let email = Email::new(parts[2]).map_err(|_| TokenError::Invalid)?;
        let iat: u64 = parts[3].parse().map_err(|_| TokenError::Invalid)?;
        let exp: u64 = parts[4].parse().map_err(|_| TokenError::Invalid)?;
        let claims = Claims::for_user(sub, email, iat, exp - iat);
        if claims.is_expired(now) {
            return Err(TokenError::Expired);
        }
        Ok(claims)
    }
}

fn service() -> (AuthService, Arc<InMemoryUserRepository>) {
    let users: Arc<InMemoryUserRepository> = Arc::new(InMemoryUserRepository::new());
    let svc = AuthService::new(
        users.clone(),
        Arc::new(FakeHasher),
        Arc::new(FakeTokens),
        Arc::new(FixedClock(NOW)),
    );
    (svc, users)
}

fn register_request(email: &str, password: &str) -> RegisterRequest {
    RegisterRequest::new(email.to_string(), password.to_string())
}

fn login_request(email: &str, password: &str) -> LoginRequest {
    LoginRequest::new(email.to_string(), password.to_string())
}

// --------------------------------------------------------------- register ----

#[tokio::test]
async fn register_persists_the_user_with_a_hashed_password_and_returns_a_session() {
    let (svc, users) = service();

    let session = svc
        .register(register_request("mom@example.com", "password123"))
        .await
        .expect("register must succeed");

    assert_eq!(session.email().as_str(), "mom@example.com");
    assert_eq!(session.expires_at(), NOW + DEFAULT_TOKEN_TTL_SECONDS);
    assert!(session.token().starts_with("tok|"));

    let stored = users
        .find_by_email(&Email::new("mom@example.com").unwrap())
        .await
        .expect("find by email")
        .expect("user must be persisted");
    assert_eq!(stored.id(), session.user_id());
    assert_eq!(stored.created_at(), NOW);
    assert_eq!(
        stored.password_hash().as_str(),
        "fake$password123",
        "the stored credential must be the hash, never the plain password"
    );
    assert_ne!(stored.password_hash().as_str(), "password123");
}

#[tokio::test]
async fn register_with_a_duplicate_email_is_a_conflict() {
    let (svc, _) = service();
    svc.register(register_request("dad@example.com", "password123"))
        .await
        .expect("first register");

    let err = svc
        .register(register_request("dad@example.com", "other-password"))
        .await
        .expect_err("duplicate email must fail");
    assert_eq!(err, AuthError::DuplicateEmail);
}

#[tokio::test]
async fn register_rejects_an_invalid_email() {
    let (svc, users) = service();
    let err = svc
        .register(register_request("not-an-email", "password123"))
        .await
        .expect_err("invalid email must fail");
    assert!(matches!(err, AuthError::Validation(_)));
    // Nothing must have been persisted.
    assert!(users
        .find_by_email(&Email::new("mom@example.com").unwrap())
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn register_rejects_a_too_short_password() {
    let (svc, _) = service();
    let err = svc
        .register(register_request("mom@example.com", "short"))
        .await
        .expect_err("short password must fail");
    match err {
        AuthError::Validation(msg) => assert!(msg.contains("password")),
        other => panic!("expected Validation, got {other:?}"),
    }
}

// ------------------------------------------------------------------ login ----

#[tokio::test]
async fn login_with_an_unknown_email_is_invalid_credentials() {
    let (svc, _) = service();
    let err = svc
        .login(login_request("ghost@example.com", "password123"))
        .await
        .expect_err("unknown email must fail");
    assert_eq!(err, AuthError::InvalidCredentials);
}

#[tokio::test]
async fn login_with_a_wrong_password_is_invalid_credentials() {
    let (svc, _) = service();
    svc.register(register_request("mom@example.com", "password123"))
        .await
        .expect("register");

    let err = svc
        .login(login_request("mom@example.com", "wrong-password"))
        .await
        .expect_err("wrong password must fail");
    assert_eq!(err, AuthError::InvalidCredentials);
}

#[tokio::test]
async fn login_success_returns_a_session_for_the_right_user() {
    let (svc, users) = service();
    let registered = svc
        .register(register_request("mom@example.com", "password123"))
        .await
        .expect("register");

    let session = svc
        .login(login_request("mom@example.com", "password123"))
        .await
        .expect("login must succeed");

    assert_eq!(session.user_id(), registered.user_id());
    assert_eq!(session.email().as_str(), "mom@example.com");
    assert_eq!(session.expires_at(), NOW + DEFAULT_TOKEN_TTL_SECONDS);

    // The issued token must verify and carry the right subject.
    let claims = FakeTokens
        .verify(session.token(), NOW)
        .expect("token must verify");
    let stored = users
        .find_by_id(registered.user_id())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(claims.sub(), stored.id());
    assert_eq!(claims.email().as_str(), "mom@example.com");
}

// ------------------------------------------- end-to-end with real adapters ----

#[tokio::test]
async fn register_and_login_end_to_end_with_real_hashing_and_jwt() {
    let users: Arc<InMemoryUserRepository> = Arc::new(InMemoryUserRepository::new());
    let issuer = Arc::new(Hs256TokenIssuer::new("e2e-secret"));
    let svc = AuthService::new(
        users.clone(),
        Arc::new(Argon2PasswordHasher::new()),
        issuer.clone(),
        Arc::new(FixedClock(NOW)),
    );

    svc.register(register_request("family@example.com", "sup3r-secret"))
        .await
        .expect("register");
    let stored = users
        .find_by_email(&Email::new("family@example.com").unwrap())
        .await
        .unwrap()
        .unwrap();
    assert!(
        stored.password_hash().as_str().starts_with("$argon2id$"),
        "real adapter must store an argon2id hash"
    );

    // Wrong password -> InvalidCredentials; right password -> a real JWT.
    let err = svc
        .login(login_request("family@example.com", "sup3r-wrong"))
        .await
        .expect_err("wrong password");
    assert_eq!(err, AuthError::InvalidCredentials);
    let session = svc
        .login(login_request("family@example.com", "sup3r-secret"))
        .await
        .expect("login");
    let claims = issuer
        .verify(session.token(), NOW)
        .expect("JWT must verify");
    assert_eq!(claims.sub(), stored.id());
    assert!(issuer
        .verify(session.token(), NOW + DEFAULT_TOKEN_TTL_SECONDS)
        .is_err());
    assert_eq!(session.user_id(), stored.id());
}

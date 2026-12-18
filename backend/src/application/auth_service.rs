//! The auth gateway application service: registration and login.
//!
//! Orchestrates the [`UserRepository`], [`PasswordHasher`], [`TokenIssuer`]
//! and [`Clock`] ports. Passwords are only ever handled as hashes; a
//! successful register/login returns a signed JWT in an [`AuthSession`].

use std::fmt;
use std::sync::Arc;

use crate::domain::claims::Claims;
use crate::domain::user::{Email, User, UserId};
use crate::ports::{Clock, PasswordHasher, RepositoryError, TokenIssuer, UserRepository};

/// Minimum accepted password length.
pub const MIN_PASSWORD_LEN: usize = 8;

/// Maximum accepted password length (guards against DoS via huge inputs).
pub const MAX_PASSWORD_LEN: usize = 1024;

/// Default JWT time-to-live: 24 hours.
pub const DEFAULT_TOKEN_TTL_SECONDS: u64 = 24 * 60 * 60;

/// A registration request.
#[derive(Clone, Debug)]
pub struct RegisterRequest {
    /// The email address to register with.
    pub email: String,
    /// The plain-text password (never stored; only its hash is persisted).
    pub password: String,
}

impl RegisterRequest {
    /// Creates a registration request.
    pub fn new(email: String, password: String) -> Self {
        Self { email, password }
    }
}

/// A login request.
#[derive(Clone, Debug)]
pub struct LoginRequest {
    /// The email address to log in with.
    pub email: String,
    /// The plain-text password to check.
    pub password: String,
}

impl LoginRequest {
    /// Creates a login request.
    pub fn new(email: String, password: String) -> Self {
        Self { email, password }
    }
}

/// The result of a successful register or login: a signed JWT plus the
/// authenticated user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthSession {
    token: String,
    expires_at: u64,
    user_id: UserId,
    email: Email,
}

impl AuthSession {
    fn new(token: String, expires_at: u64, user_id: UserId, email: Email) -> Self {
        Self {
            token,
            expires_at,
            user_id,
            email,
        }
    }

    /// The signed JWT, to be sent as an `Authorization: Bearer` token.
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Unix timestamp (seconds) at which the token expires.
    pub fn expires_at(&self) -> u64 {
        self.expires_at
    }

    /// The authenticated user's id.
    pub fn user_id(&self) -> UserId {
        self.user_id
    }

    /// The authenticated user's email.
    pub fn email(&self) -> &Email {
        &self.email
    }
}

/// Errors the auth service can return. Inbound adapters map these onto HTTP
/// status codes (400 / 401 / 409 / 500).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthError {
    /// The request failed validation (bad email, weak password, ...).
    Validation(String),
    /// The email is already registered.
    DuplicateEmail,
    /// Unknown email or wrong password. Deliberately a single variant so
    /// callers cannot distinguish "no such user" from "wrong password".
    InvalidCredentials,
    /// An unexpected infrastructure failure.
    Storage(String),
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Validation(msg) => write!(f, "validation failed: {msg}"),
            Self::DuplicateEmail => f.write_str("email already registered"),
            Self::InvalidCredentials => f.write_str("invalid credentials"),
            Self::Storage(msg) => write!(f, "internal error: {msg}"),
        }
    }
}

impl std::error::Error for AuthError {}

/// The auth gateway service.
///
/// Depends only on ports, held behind `Arc<dyn ...>` so the HTTP adapter and
/// tests can wire any implementation (Postgres, in-memory, real argon2/JWT
/// or fakes).
pub struct AuthService {
    users: Arc<dyn UserRepository>,
    hasher: Arc<dyn PasswordHasher>,
    tokens: Arc<dyn TokenIssuer>,
    clock: Arc<dyn Clock>,
    token_ttl_seconds: u64,
}

impl AuthService {
    /// Creates the service with the default token TTL
    /// ([`DEFAULT_TOKEN_TTL_SECONDS`]).
    pub fn new(
        users: Arc<dyn UserRepository>,
        hasher: Arc<dyn PasswordHasher>,
        tokens: Arc<dyn TokenIssuer>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            users,
            hasher,
            tokens,
            clock,
            token_ttl_seconds: DEFAULT_TOKEN_TTL_SECONDS,
        }
    }

    /// Overrides the token TTL (seconds).
    pub fn with_token_ttl(mut self, ttl_seconds: u64) -> Self {
        self.token_ttl_seconds = ttl_seconds;
        self
    }

    /// Registers a new user and returns a session with a signed JWT.
    ///
    /// Returns [`AuthError::DuplicateEmail`] when the email is taken and
    /// [`AuthError::Validation`] for malformed input.
    pub async fn register(&self, request: RegisterRequest) -> Result<AuthSession, AuthError> {
        let email = Email::new(&request.email).map_err(|e| AuthError::Validation(e.to_string()))?;
        validate_password(&request.password)?;

        let now = self.clock.now();
        let password_hash = self
            .hasher
            .hash(&request.password)
            .map_err(|e| AuthError::Storage(e.to_string()))?;
        let user = User::new(UserId::new(), email, password_hash, now);
        self.users.save(&user).await.map_err(|e| match e {
            RepositoryError::DuplicateEmail => AuthError::DuplicateEmail,
            other => AuthError::Storage(other.to_string()),
        })?;

        self.session_for(&user, now)
    }

    /// Logs a user in and returns a session with a signed JWT.
    ///
    /// Returns [`AuthError::InvalidCredentials`] for an unknown email or a
    /// wrong password alike.
    pub async fn login(&self, request: LoginRequest) -> Result<AuthSession, AuthError> {
        let email = Email::new(&request.email).map_err(|e| AuthError::Validation(e.to_string()))?;
        let Some(user) = self
            .users
            .find_by_email(&email)
            .await
            .map_err(|e| AuthError::Storage(e.to_string()))?
        else {
            return Err(AuthError::InvalidCredentials);
        };
        let matches = self
            .hasher
            .verify(&request.password, user.password_hash())
            .map_err(|e| AuthError::Storage(e.to_string()))?;
        if !matches {
            return Err(AuthError::InvalidCredentials);
        }

        let now = self.clock.now();
        self.session_for(&user, now)
    }

    /// Issues a JWT for `user` and wraps it in an [`AuthSession`].
    fn session_for(&self, user: &User, now: u64) -> Result<AuthSession, AuthError> {
        let claims = Claims::for_user(user.id(), user.email().clone(), now, self.token_ttl_seconds);
        let token = self
            .tokens
            .issue(&claims)
            .map_err(|e| AuthError::Storage(e.to_string()))?;
        Ok(AuthSession::new(
            token,
            claims.expires_at(),
            user.id(),
            user.email().clone(),
        ))
    }
}

/// Validates a plain password against the length policy.
fn validate_password(password: &str) -> Result<(), AuthError> {
    if password.len() < MIN_PASSWORD_LEN {
        return Err(AuthError::Validation(format!(
            "password must be at least {MIN_PASSWORD_LEN} characters"
        )));
    }
    if password.len() > MAX_PASSWORD_LEN {
        return Err(AuthError::Validation(format!(
            "password must not exceed {MAX_PASSWORD_LEN} characters"
        )));
    }
    Ok(())
}

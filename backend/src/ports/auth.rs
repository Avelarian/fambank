//! Auth-related outbound ports: password hashing, JWT issuing/verifying and
//! a clock. The domain/application core depends on these traits; concrete
//! adapters (argon2, HS256 JWT, system clock) live in [`crate::adapters`].

use std::fmt;

use crate::domain::claims::Claims;
use crate::domain::user::PasswordHash;

/// Hashes and verifies passwords. Implementations must never return or store
/// the plain password.
pub trait PasswordHasher: Send + Sync {
    /// Hashes a plain password into a [`PasswordHash`].
    fn hash(&self, password: &str) -> Result<PasswordHash, PasswordHashingError>;

    /// Checks a plain password against a stored [`PasswordHash`].
    fn verify(&self, password: &str, hash: &PasswordHash) -> Result<bool, PasswordHashingError>;
}

/// Errors a [`PasswordHasher`] can return.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasswordHashingError {
    /// Hashing failed (e.g. RNG or algorithm failure).
    HashingFailed(String),
    /// The stored hash is malformed and cannot be verified.
    InvalidHash(String),
}

impl fmt::Display for PasswordHashingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HashingFailed(msg) => write!(f, "password hashing failed: {msg}"),
            Self::InvalidHash(msg) => write!(f, "stored password hash is invalid: {msg}"),
        }
    }
}

impl std::error::Error for PasswordHashingError {}

/// Signs and verifies authentication tokens (the JWT auth gateway port).
pub trait TokenIssuer: Send + Sync {
    /// Signs the given claims into a compact token string.
    fn issue(&self, claims: &Claims) -> Result<String, TokenError>;

    /// Verifies a token and returns its claims. `now` is the current unix
    /// time in seconds, used for expiry checks.
    fn verify(&self, token: &str, now: u64) -> Result<Claims, TokenError>;
}

/// Errors a [`TokenIssuer`] can return when verifying.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenError {
    /// The token is malformed, has a bad signature or uses an unexpected
    /// algorithm.
    Invalid,
    /// The token is well-formed but expired at the given time.
    Expired,
}

impl fmt::Display for TokenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid => f.write_str("invalid token"),
            Self::Expired => f.write_str("token expired"),
        }
    }
}

impl std::error::Error for TokenError {}

/// A source of the current time, in unix seconds. Lets the application core
/// stay deterministic in tests.
pub trait Clock: Send + Sync {
    /// Current unix time in seconds.
    fn now(&self) -> u64;
}

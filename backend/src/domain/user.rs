//! User domain types: identity, credentials and the user aggregate.

use std::fmt;
use std::str::FromStr;

use uuid::Uuid;

/// Maximum accepted length of an email address.
pub const EMAIL_MAX_LEN: usize = 254;

/// Unique identifier of a user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UserId(Uuid);

impl UserId {
    /// Generates a new random user id.
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    /// Returns the underlying UUID.
    pub fn as_uuid(self) -> Uuid {
        self.0
    }
}

impl Default for UserId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for UserId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.to_string())
    }
}

impl FromStr for UserId {
    type Err = UserIdParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(s).map(Self).map_err(|_| UserIdParseError)
    }
}

/// Error returned when parsing a [`UserId`] from a string fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserIdParseError;

impl fmt::Display for UserIdParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid user id: expected a UUID")
    }
}

impl std::error::Error for UserIdParseError {}

/// A validated email address.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Email(String);

impl Email {
    /// Validates and normalizes an email address (trims surrounding whitespace).
    pub fn new(value: impl Into<String>) -> Result<Self, EmailError> {
        let trimmed = value.into().trim().to_string();
        if trimmed.is_empty() {
            return Err(EmailError::Empty);
        }
        if trimmed.len() > EMAIL_MAX_LEN {
            return Err(EmailError::TooLong);
        }
        if !trimmed.contains('@') {
            return Err(EmailError::MissingAt);
        }
        Ok(Self(trimmed))
    }

    /// Returns the email as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Email {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for Email {
    type Err = EmailError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

/// Errors that can occur while validating an [`Email`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmailError {
    /// The address is empty (after trimming).
    Empty,
    /// The address exceeds [`EMAIL_MAX_LEN`].
    TooLong,
    /// The address contains no `@`.
    MissingAt,
}

impl fmt::Display for EmailError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("email must not be empty"),
            Self::TooLong => write!(f, "email must not exceed {EMAIL_MAX_LEN} characters"),
            Self::MissingAt => f.write_str("email must contain '@'"),
        }
    }
}

impl std::error::Error for EmailError {}

/// A hashed password.
///
/// The plain password is never stored; only the hash produced by the
/// hashing algorithm. Its `Debug` impl is redacted so hashes never leak
/// into logs.
#[derive(Clone, PartialEq, Eq)]
pub struct PasswordHash(String);

impl PasswordHash {
    /// Wraps an already-computed password hash.
    pub fn new(hash: impl Into<String>) -> Result<Self, PasswordHashError> {
        let hash = hash.into();
        if hash.is_empty() {
            return Err(PasswordHashError::Empty);
        }
        Ok(Self(hash))
    }

    /// Returns the hash as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for PasswordHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PasswordHash([REDACTED])")
    }
}

/// Errors that can occur while wrapping a [`PasswordHash`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasswordHashError {
    /// The hash is empty.
    Empty,
}

impl fmt::Display for PasswordHashError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("password hash must not be empty"),
        }
    }
}

impl std::error::Error for PasswordHashError {}

/// The user aggregate: identity + credentials.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    id: UserId,
    email: Email,
    password_hash: PasswordHash,
    created_at: u64,
}

impl User {
    /// Creates a new user aggregate.
    pub fn new(id: UserId, email: Email, password_hash: PasswordHash, created_at: u64) -> Self {
        Self {
            id,
            email,
            password_hash,
            created_at,
        }
    }

    /// The user's unique id.
    pub fn id(&self) -> UserId {
        self.id
    }

    /// The user's email address.
    pub fn email(&self) -> &Email {
        &self.email
    }

    /// The stored password hash (never the plain password).
    pub fn password_hash(&self) -> &PasswordHash {
        &self.password_hash
    }

    /// Unix timestamp (seconds) of when the user was created.
    pub fn created_at(&self) -> u64 {
        self.created_at
    }
}

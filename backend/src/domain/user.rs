//! User domain types.

use std::error::Error;
use std::fmt;
use std::str::FromStr;

use uuid::Uuid;

/// Unique identifier of a user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UserId(Uuid);

impl UserId {
    /// Generates a new random user id.
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    /// Wraps an existing UUID.
    pub fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }

    /// Returns the underlying UUID.
    pub fn as_uuid(&self) -> &Uuid {
        &self.0
    }
}

impl Default for UserId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for UserId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for UserId {
    type Err = uuid::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(s).map(Self)
    }
}

/// A validated email address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Email(String);

/// Errors returned when parsing an [`Email`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmailError {
    /// The input was empty or only whitespace.
    Empty,
    /// The input contained no `@`.
    MissingAt,
    /// The local part (before `@`) was empty.
    EmptyLocalPart,
    /// The domain (after `@`) was empty.
    EmptyDomain,
    /// The domain contained no dot.
    MissingDotInDomain,
    /// The input contained whitespace inside the address.
    Whitespace,
}

impl fmt::Display for EmailError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::Empty => "email must not be empty",
            Self::MissingAt => "email must contain '@'",
            Self::EmptyLocalPart => "email local part must not be empty",
            Self::EmptyDomain => "email domain must not be empty",
            Self::MissingDotInDomain => "email domain must contain a dot",
            Self::Whitespace => "email must not contain whitespace",
        };
        f.write_str(message)
    }
}

impl Error for EmailError {}

impl Email {
    /// Parses and validates an email address, trimming surrounding whitespace.
    pub fn parse(input: impl Into<String>) -> Result<Self, EmailError> {
        let trimmed = input.into().trim().to_owned();
        if trimmed.is_empty() {
            return Err(EmailError::Empty);
        }
        if trimmed.chars().any(char::is_whitespace) {
            return Err(EmailError::Whitespace);
        }
        let (local, domain) = trimmed.split_once('@').ok_or(EmailError::MissingAt)?;
        if local.is_empty() {
            return Err(EmailError::EmptyLocalPart);
        }
        if domain.is_empty() {
            return Err(EmailError::EmptyDomain);
        }
        if !domain.contains('.') {
            return Err(EmailError::MissingDotInDomain);
        }
        Ok(Self(trimmed))
    }

    /// Returns the address as a string slice.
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
        Self::parse(s)
    }
}

/// A hashed password. Plain-text passwords are never stored.
///
/// The hash is redacted from both `Debug` and `Display` output so it can
/// never leak into logs accidentally.
#[derive(Clone, PartialEq, Eq)]
pub struct PasswordHash(String);

/// Error returned when a password hash is empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordHashError;

impl fmt::Display for PasswordHashError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("password hash must not be empty")
    }
}

impl Error for PasswordHashError {}

impl PasswordHash {
    /// Wraps an already-hashed password, rejecting empty input.
    pub fn new(hash: impl Into<String>) -> Result<Self, PasswordHashError> {
        let trimmed = hash.into().trim().to_owned();
        if trimmed.is_empty() {
            return Err(PasswordHashError);
        }
        Ok(Self(trimmed))
    }

    /// Returns the raw hash, e.g. for persistence.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for PasswordHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("PasswordHash").field(&"<redacted>").finish()
    }
}

impl fmt::Display for PasswordHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Immutable user aggregate.
#[derive(Debug, Clone)]
pub struct User {
    id: UserId,
    email: Email,
    password_hash: PasswordHash,
}

impl User {
    /// Creates a user with an explicit id.
    pub fn new(id: UserId, email: Email, password_hash: PasswordHash) -> Self {
        Self {
            id,
            email,
            password_hash,
        }
    }

    /// Registers a new user with a freshly generated id.
    pub fn register(email: Email, password_hash: PasswordHash) -> Self {
        Self::new(UserId::new(), email, password_hash)
    }

    /// The user's unique id.
    pub fn id(&self) -> &UserId {
        &self.id
    }

    /// The user's email address.
    pub fn email(&self) -> &Email {
        &self.email
    }

    /// The user's hashed password.
    pub fn password_hash(&self) -> &PasswordHash {
        &self.password_hash
    }
}

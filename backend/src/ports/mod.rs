//! Outbound ports: the interfaces the domain core uses to talk to storage.
//!
//! Adapters (e.g. the Postgres repository in [`crate::adapters`]) implement
//! these traits; the domain never depends on a concrete database.

use std::fmt;

use async_trait::async_trait;

use crate::domain::transaction::Transaction;
use crate::domain::user::{Email, User, UserId};

mod auth;

pub use auth::{Clock, PasswordHasher, PasswordHashingError, TokenError, TokenIssuer};

/// Errors a repository can return.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepositoryError {
    /// No row matched the query.
    NotFound,
    /// A uniqueness constraint was violated (e.g. email already registered).
    DuplicateEmail,
    /// Any other storage failure.
    Storage(String),
}

impl fmt::Display for RepositoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("not found"),
            Self::DuplicateEmail => f.write_str("email already registered"),
            Self::Storage(msg) => write!(f, "storage error: {msg}"),
        }
    }
}

impl std::error::Error for RepositoryError {}

/// Persistence port for users.
#[async_trait]
pub trait UserRepository: Send + Sync {
    /// Persists a new user. Returns [`RepositoryError::DuplicateEmail`] when
    /// the email is already taken.
    async fn save(&self, user: &User) -> Result<(), RepositoryError>;

    /// Looks a user up by id.
    async fn find_by_id(&self, id: UserId) -> Result<Option<User>, RepositoryError>;

    /// Looks a user up by email address.
    async fn find_by_email(&self, email: &Email) -> Result<Option<User>, RepositoryError>;
}

/// Persistence port for transactions.
#[async_trait]
pub trait TransactionRepository: Send + Sync {
    /// Persists a new transaction.
    async fn save(&self, transaction: &Transaction) -> Result<(), RepositoryError>;

    /// Lists all transactions owned by `user_id`, newest first.
    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<Transaction>, RepositoryError>;
}

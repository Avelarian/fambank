//! Postgres implementation of [`UserRepository`].

use std::str::FromStr;

use async_trait::async_trait;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::domain::user::{Email, PasswordHash, User, UserId};
use crate::ports::{RepositoryError, UserRepository};

use super::map_sqlx_error;

/// `users` table: uniqueness constraint on `email`.
const EMAIL_CONSTRAINT: &str = "users_email_key";

/// [`UserRepository`] backed by a Postgres connection pool.
pub struct PgUserRepository {
    pool: PgPool,
}

impl PgUserRepository {
    /// Creates the repository from a Postgres connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn decode<T, E>(result: Result<T, E>) -> Result<T, sqlx::Error>
where
    E: std::error::Error + Send + Sync + 'static,
{
    result.map_err(|e| sqlx::Error::Decode(Box::new(e)))
}

/// Maps a `users` row to the [`User`] aggregate.
fn row_to_user(row: &sqlx::postgres::PgRow) -> Result<User, sqlx::Error> {
    let id: Uuid = row.try_get("id")?;
    let email: String = row.try_get("email")?;
    let password_hash: String = row.try_get("password_hash")?;
    let created_at: i64 = row.try_get("created_at")?;
    Ok(User::new(
        decode(UserId::from_str(&id.to_string()))?,
        decode(Email::new(email))?,
        decode(PasswordHash::new(password_hash))?,
        created_at as u64,
    ))
}

#[async_trait]
impl UserRepository for PgUserRepository {
    async fn save(&self, user: &User) -> Result<(), RepositoryError> {
        sqlx::query(
            "INSERT INTO users (id, email, password_hash, created_at) VALUES ($1, $2, $3, $4)",
        )
        .bind(user.id().as_uuid())
        .bind(user.email().as_str())
        .bind(user.password_hash().as_str())
        .bind(user.created_at() as i64)
        .execute(&self.pool)
        .await
        .map_err(|e| map_sqlx_error(e, EMAIL_CONSTRAINT))?;
        Ok(())
    }

    async fn find_by_id(&self, id: UserId) -> Result<Option<User>, RepositoryError> {
        let row =
            sqlx::query("SELECT id, email, password_hash, created_at FROM users WHERE id = $1")
                .bind(id.as_uuid())
                .fetch_optional(&self.pool)
                .await
                .map_err(|e| map_sqlx_error(e, EMAIL_CONSTRAINT))?;
        row.map(|r| row_to_user(&r))
            .transpose()
            .map_err(|e| RepositoryError::Storage(e.to_string()))
    }

    async fn find_by_email(&self, email: &Email) -> Result<Option<User>, RepositoryError> {
        let row =
            sqlx::query("SELECT id, email, password_hash, created_at FROM users WHERE email = $1")
                .bind(email.as_str())
                .fetch_optional(&self.pool)
                .await
                .map_err(|e| map_sqlx_error(e, EMAIL_CONSTRAINT))?;
        row.map(|r| row_to_user(&r))
            .transpose()
            .map_err(|e| RepositoryError::Storage(e.to_string()))
    }
}

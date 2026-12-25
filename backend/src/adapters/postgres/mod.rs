//! Postgres adapter: implements the repository ports against a real
//! Postgres database, and applies the SQL migrations in `migrations/`.

mod category_repo;
mod metrics_repo;
mod transaction_repo;
mod user_repo;

pub use category_repo::PgCategoryRepository;
pub use metrics_repo::PgMetricsRepository;
pub use transaction_repo::PgTransactionRepository;
pub use user_repo::PgUserRepository;

use sqlx::PgPool;

/// Runs the embedded SQL migrations (`backend/migrations/*.sql`) against the
/// given pool. Safe to call repeatedly: applied migrations are tracked in
/// the `_sqlx_migrations` table.
pub async fn run_migrations(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    sqlx::migrate!("./migrations").run(pool).await
}

/// Maps a [`sqlx::Error`] onto a [`RepositoryError`].
///
/// `context` names the uniqueness constraint to blame for
/// [`RepositoryError::DuplicateEmail`], e.g. `"users_email_key"`.
fn map_sqlx_error(err: sqlx::Error, context: &str) -> crate::ports::RepositoryError {
    use crate::ports::RepositoryError;
    match &err {
        sqlx::Error::Database(db_err) if db_err.is_unique_violation() => {
            if db_err.constraint() == Some(context) {
                RepositoryError::DuplicateEmail
            } else {
                RepositoryError::Storage(err.to_string())
            }
        }
        sqlx::Error::RowNotFound => RepositoryError::NotFound,
        _ => RepositoryError::Storage(err.to_string()),
    }
}

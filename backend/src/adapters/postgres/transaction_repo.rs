//! Postgres implementation of [`TransactionRepository`].

use std::str::FromStr;

use async_trait::async_trait;
use chrono::NaiveDate;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::domain::category::CategoryId;
use crate::domain::transaction::{Money, Note, Transaction, TransactionId, TransactionType};
use crate::domain::user::UserId;
use crate::ports::{RepositoryError, TransactionRepository};

use super::map_sqlx_error;

/// No uniqueness constraints on `transactions`; kept for a uniform
/// [`map_sqlx_error`] call site.
const NO_CONSTRAINT: &str = "";

/// [`TransactionRepository`] backed by a Postgres connection pool.
pub struct PgTransactionRepository {
    pool: PgPool,
}

impl PgTransactionRepository {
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

/// Maps a `transactions` row to the [`Transaction`] aggregate.
fn row_to_transaction(row: &sqlx::postgres::PgRow) -> Result<Transaction, sqlx::Error> {
    let id: Uuid = row.try_get("id")?;
    let user_uuid: Uuid = row.try_get("user_id")?;
    let amount_cents: i64 = row.try_get("amount_cents")?;
    let category_uuid: Option<Uuid> = row.try_get("category_id")?;
    let category_id = match category_uuid {
        Some(uuid) => Some(decode(CategoryId::from_str(&uuid.to_string()))?),
        None => None,
    };
    let note: String = row.try_get("note")?;
    let date: NaiveDate = row.try_get("date")?;
    let type_text: String = row.try_get("type")?;
    let transaction = Transaction::reconstitute(
        decode(TransactionId::from_str(&id.to_string()))?,
        decode(UserId::from_str(&user_uuid.to_string()))?,
        Money::from_cents(amount_cents),
        category_id,
        decode(Note::new(note))?,
        date,
        decode(TransactionType::from_str(&type_text))?,
    );
    Ok(transaction)
}

#[async_trait]
impl TransactionRepository for PgTransactionRepository {
    async fn save(&self, transaction: &Transaction) -> Result<(), RepositoryError> {
        sqlx::query(
            "INSERT INTO transactions (id, user_id, amount_cents, category_id, note, date, type) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(transaction.id().as_uuid())
        .bind(transaction.user_id().as_uuid())
        .bind(transaction.amount().to_cents())
        .bind(transaction.category_id().map(|id| id.as_uuid()))
        .bind(transaction.note().as_str())
        .bind(transaction.date())
        .bind(transaction.transaction_type().as_str())
        .execute(&self.pool)
        .await
        .map_err(|e| map_sqlx_error(e, NO_CONSTRAINT))?;
        Ok(())
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<Transaction>, RepositoryError> {
        let rows = sqlx::query(
            "SELECT id, user_id, amount_cents, category_id, note, date, type \
             FROM transactions WHERE user_id = $1 \
             ORDER BY date DESC, id DESC",
        )
        .bind(user_id.as_uuid())
        .fetch_all(&self.pool)
        .await
        .map_err(|e| map_sqlx_error(e, NO_CONSTRAINT))?;
        rows.iter()
            .map(row_to_transaction)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| RepositoryError::Storage(e.to_string()))
    }
}

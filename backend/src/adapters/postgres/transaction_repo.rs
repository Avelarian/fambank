//! Postgres implementation of [`TransactionRepository`].
//!
//! `save` and `delete` keep the pre-computed `monthly_summaries` table in
//! sync with the transactions: each mutation and its summary upsert/retract
//! run inside a single database transaction, so the summaries are always
//! consistent with the transactions (spec 002, ticket T4).

use std::str::FromStr;

use async_trait::async_trait;
use chrono::NaiveDate;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::domain::category::CategoryId;
use crate::domain::metrics::Month;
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

/// The `YYYY-MM` month key of a transaction date.
fn month_of(date: NaiveDate) -> String {
    Month::from_date(date).as_str()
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
        // The transaction insert and the summary upsert are one atomic unit.
        let mut db = self
            .pool
            .begin()
            .await
            .map_err(|e| map_sqlx_error(e, NO_CONSTRAINT))?;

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
        .execute(&mut *db)
        .await
        .map_err(|e| map_sqlx_error(e, NO_CONSTRAINT))?;

        upsert_summary(&mut db, transaction, 1).await?;

        db.commit()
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

    async fn delete(
        &self,
        user_id: UserId,
        transaction_id: TransactionId,
    ) -> Result<(), RepositoryError> {
        // The delete and the summary retraction are one atomic unit.
        let mut db = self
            .pool
            .begin()
            .await
            .map_err(|e| map_sqlx_error(e, NO_CONSTRAINT))?;

        let row = sqlx::query(
            "SELECT amount_cents, category_id, date FROM transactions \
             WHERE id = $1 AND user_id = $2",
        )
        .bind(transaction_id.as_uuid())
        .bind(user_id.as_uuid())
        .fetch_optional(&mut *db)
        .await
        .map_err(|e| map_sqlx_error(e, NO_CONSTRAINT))?;
        let Some(row) = row else {
            return Err(RepositoryError::NotFound);
        };
        let amount_cents: i64 = row.try_get("amount_cents").map_err(RepositoryError::from)?;
        let category_uuid: Option<Uuid> =
            row.try_get("category_id").map_err(RepositoryError::from)?;
        let date: NaiveDate = row.try_get("date").map_err(RepositoryError::from)?;

        sqlx::query("DELETE FROM transactions WHERE id = $1 AND user_id = $2")
            .bind(transaction_id.as_uuid())
            .bind(user_id.as_uuid())
            .execute(&mut *db)
            .await
            .map_err(|e| map_sqlx_error(e, NO_CONSTRAINT))?;

        retract_summary(
            &mut db,
            user_id,
            month_of(date),
            category_uuid,
            amount_cents,
        )
        .await?;

        db.commit()
            .await
            .map_err(|e| map_sqlx_error(e, NO_CONSTRAINT))?;
        Ok(())
    }
}

/// Adds `sign * amount` to the summary row of `transaction` (`sign` is +1 on
/// create). The `ON CONFLICT` target matches the unique expression index
/// `(user_id, month, COALESCE(category_id, sentinel))` from the migration
/// (the zero UUID is the sentinel for a NULL `category_id`), so
/// uncategorized rows upsert correctly too.
async fn upsert_summary(
    db: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    transaction: &Transaction,
    sign: i64,
) -> Result<(), RepositoryError> {
    sqlx::query(
        "INSERT INTO monthly_summaries (user_id, month, category_id, total_cents, transaction_count) \
         VALUES ($1, $2, $3, $4, $5) \
         ON CONFLICT (user_id, month, COALESCE(category_id, '00000000-0000-0000-0000-000000000000'::uuid)) \
         DO UPDATE SET \
             total_cents = monthly_summaries.total_cents + EXCLUDED.total_cents, \
             transaction_count = monthly_summaries.transaction_count + EXCLUDED.transaction_count",
    )
    .bind(transaction.user_id().as_uuid())
    .bind(month_of(transaction.date()))
    .bind(transaction.category_id().map(|id| id.as_uuid()))
    .bind(sign * transaction.amount().to_cents())
    .bind(sign)
    .execute(&mut **db)
    .await
    .map_err(|e| map_sqlx_error(e, NO_CONSTRAINT))?;
    Ok(())
}

/// Retracts a deleted transaction's contribution from its summary row. When
/// the deleted transaction was the last one of its (month, category), the
/// row is deleted outright (the `transaction_count > 0` check constraint
/// forbids updating it to zero first); otherwise the row is decremented.
async fn retract_summary(
    db: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user_id: UserId,
    month: String,
    category_id: Option<Uuid>,
    amount_cents: i64,
) -> Result<(), RepositoryError> {
    sqlx::query(
        "DELETE FROM monthly_summaries \
         WHERE user_id = $1 AND month = $2 AND category_id IS NOT DISTINCT FROM $3 \
           AND transaction_count <= 1",
    )
    .bind(user_id.as_uuid())
    .bind(&month)
    .bind(category_id)
    .execute(&mut **db)
    .await
    .map_err(|e| map_sqlx_error(e, NO_CONSTRAINT))?;

    sqlx::query(
        "UPDATE monthly_summaries \
         SET total_cents = total_cents - $4, transaction_count = transaction_count - 1 \
         WHERE user_id = $1 AND month = $2 AND category_id IS NOT DISTINCT FROM $3 \
           AND transaction_count > 1",
    )
    .bind(user_id.as_uuid())
    .bind(&month)
    .bind(category_id)
    .bind(amount_cents)
    .execute(&mut **db)
    .await
    .map_err(|e| map_sqlx_error(e, NO_CONSTRAINT))?;
    Ok(())
}

impl From<sqlx::Error> for RepositoryError {
    fn from(err: sqlx::Error) -> Self {
        map_sqlx_error(err, NO_CONSTRAINT)
    }
}

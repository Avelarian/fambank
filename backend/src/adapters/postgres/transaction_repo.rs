//! Postgres implementation of [`TransactionRepository`].
//!
//! Every write keeps the pre-computed `monthly_summaries` table in sync
//! *atomically* (spec 002, ticket T4): `save` inserts the transaction and
//! upserts its (user, month, category) summary row in one database
//! transaction, `delete` removes both in one database transaction.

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

/// Adds `transaction`'s amount to its (user, month, category) summary row.
///
/// The `COALESCE` conflict target matches the unique expression index on
/// `monthly_summaries`, so uncategorized (NULL `category_id`) rows upsert
/// too.
async fn add_to_summary(
    conn: &mut sqlx::postgres::PgConnection,
    transaction: &Transaction,
) -> Result<(), sqlx::Error> {
    let month = Month::from_date(transaction.date()).as_str();
    sqlx::query(
        "INSERT INTO monthly_summaries (user_id, month, category_id, total_cents, transaction_count) \
         VALUES ($1, $2, $3, $4, 1) \
         ON CONFLICT (user_id, month, COALESCE(category_id, '00000000-0000-0000-0000-000000000000'::uuid)) \
         DO UPDATE SET total_cents = monthly_summaries.total_cents + EXCLUDED.total_cents, \
                       transaction_count = monthly_summaries.transaction_count + EXCLUDED.transaction_count",
    )
    .bind(transaction.user_id().as_uuid())
    .bind(month)
    .bind(transaction.category_id().map(|id| id.as_uuid()))
    .bind(transaction.amount().to_cents())
    .execute(conn)
    .await?;
    Ok(())
}

/// Subtracts the (already fetched) transaction's amount from its summary row
/// and drops the row when no transactions remain for it.
async fn remove_from_summary(
    conn: &mut sqlx::postgres::PgConnection,
    user_id: UserId,
    month: &str,
    category_id: Option<CategoryId>,
    amount_cents: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE monthly_summaries \
         SET total_cents = total_cents - $4, transaction_count = transaction_count - 1 \
         WHERE user_id = $1 AND month = $2 AND category_id IS NOT DISTINCT FROM $3",
    )
    .bind(user_id.as_uuid())
    .bind(month)
    .bind(category_id.map(|id| id.as_uuid()))
    .bind(amount_cents)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "DELETE FROM monthly_summaries \
         WHERE user_id = $1 AND month = $2 AND category_id IS NOT DISTINCT FROM $3 \
           AND transaction_count <= 0",
    )
    .bind(user_id.as_uuid())
    .bind(month)
    .bind(category_id.map(|id| id.as_uuid()))
    .execute(&mut *conn)
    .await?;
    Ok(())
}

#[async_trait]
impl TransactionRepository for PgTransactionRepository {
    async fn save(&self, transaction: &Transaction) -> Result<(), RepositoryError> {
        // Insert + summary upsert in one database transaction: the metrics
        // never observe a transaction without its summary row.
        let mut tx = self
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
        .execute(&mut *tx)
        .await
        .map_err(|e| map_sqlx_error(e, NO_CONSTRAINT))?;
        add_to_summary(&mut tx, transaction)
            .await
            .map_err(|e| map_sqlx_error(e, NO_CONSTRAINT))?;
        tx.commit()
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
        // Fetch + delete + summary retraction in one database transaction.
        let mut tx = self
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
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| map_sqlx_error(e, NO_CONSTRAINT))?;
        let Some(row) = row else {
            // Dropping the transaction rolls it back; nothing was written.
            return Err(RepositoryError::NotFound);
        };
        let amount_cents: i64 = row
            .try_get("amount_cents")
            .map_err(|e| RepositoryError::Storage(e.to_string()))?;
        let category_uuid: Option<Uuid> = row
            .try_get("category_id")
            .map_err(|e| RepositoryError::Storage(e.to_string()))?;
        let date: NaiveDate = row
            .try_get("date")
            .map_err(|e| RepositoryError::Storage(e.to_string()))?;
        let category_id = category_uuid
            .map(|uuid| CategoryId::from_str(&uuid.to_string()))
            .transpose()
            .map_err(|e| RepositoryError::Storage(e.to_string()))?;

        sqlx::query("DELETE FROM transactions WHERE id = $1 AND user_id = $2")
            .bind(transaction_id.as_uuid())
            .bind(user_id.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(|e| map_sqlx_error(e, NO_CONSTRAINT))?;
        remove_from_summary(
            &mut tx,
            user_id,
            &Month::from_date(date).as_str(),
            category_id,
            amount_cents,
        )
        .await
        .map_err(|e| map_sqlx_error(e, NO_CONSTRAINT))?;
        tx.commit()
            .await
            .map_err(|e| map_sqlx_error(e, NO_CONSTRAINT))?;
        Ok(())
    }
}

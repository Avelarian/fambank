//! Postgres implementation of [`MetricsRepository`]: reads the pre-computed
//! `monthly_summaries` table (spec 002, ticket T4). No live `GROUP BY` over
//! `transactions` — the summaries are maintained atomically by
//! [`PgTransactionRepository`](super::PgTransactionRepository) on every
//! transaction create/delete.

use std::str::FromStr;

use async_trait::async_trait;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::domain::category::{CategoryId, CategoryType};
use crate::domain::metrics::{
    CategoryMonthlyTotal, CategorySpending, MetricsRepository, MetricsRepositoryError, Month,
    MonthlyTotals,
};
use crate::domain::user::UserId;

/// [`MetricsRepository`] backed by a Postgres connection pool.
pub struct PgMetricsRepository {
    pool: PgPool,
}

impl PgMetricsRepository {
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

fn map_sqlx_error(err: sqlx::Error) -> MetricsRepositoryError {
    match err {
        sqlx::Error::RowNotFound => MetricsRepositoryError::NotFound,
        _ => MetricsRepositoryError::Storage(err.to_string()),
    }
}

#[async_trait]
impl MetricsRepository for PgMetricsRepository {
    async fn spending_by_category(
        &self,
        user_id: UserId,
        month: Month,
    ) -> Result<Vec<CategorySpending>, MetricsRepositoryError> {
        // Uncategorized (NULL category_id) rows are excluded: this is the
        // per-category breakdown. Category name/type are joined from
        // `categories` (renames show up automatically, like everywhere else).
        let rows = sqlx::query(
            "SELECT ms.category_id, c.name, c.type, ms.total_cents, ms.transaction_count \
             FROM monthly_summaries ms \
             JOIN categories c ON c.id = ms.category_id \
             WHERE ms.user_id = $1 AND ms.month = $2 \
             ORDER BY ms.total_cents ASC, c.name ASC, ms.category_id ASC",
        )
        .bind(user_id.as_uuid())
        .bind(month.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        rows.iter()
            .map(|row| {
                let category_uuid: Uuid = row.try_get("category_id")?;
                let name: String = row.try_get("name")?;
                let type_text: String = row.try_get("type")?;
                let total_cents: i64 = row.try_get("total_cents")?;
                let transaction_count: i64 = row.try_get("transaction_count")?;
                Ok(CategorySpending::new(
                    decode(CategoryId::from_str(&category_uuid.to_string()))?,
                    name,
                    decode(CategoryType::from_str(&type_text))?,
                    total_cents,
                    transaction_count,
                ))
            })
            .collect::<Result<Vec<_>, sqlx::Error>>()
            .map_err(|e| MetricsRepositoryError::Storage(e.to_string()))
    }

    async fn totals_for_month(
        &self,
        user_id: UserId,
        month: Month,
    ) -> Result<MonthlyTotals, MetricsRepositoryError> {
        // All summary rows of the month, including the uncategorized
        // (NULL category_id) row: income = positive totals, expenses =
        // magnitude of the negative ones.
        let row = sqlx::query(
            "SELECT COALESCE(SUM(total_cents) FILTER (WHERE total_cents > 0), 0)::bigint AS income_cents, \
                    COALESCE(-SUM(total_cents) FILTER (WHERE total_cents < 0), 0)::bigint AS expense_cents, \
                    COALESCE(SUM(transaction_count), 0)::bigint AS transaction_count \
             FROM monthly_summaries \
             WHERE user_id = $1 AND month = $2",
        )
        .bind(user_id.as_uuid())
        .bind(month.as_str())
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        let income_cents: i64 = row.try_get("income_cents").map_err(map_sqlx_error)?;
        let expense_cents: i64 = row.try_get("expense_cents").map_err(map_sqlx_error)?;
        let transaction_count: i64 = row.try_get("transaction_count").map_err(map_sqlx_error)?;
        Ok(MonthlyTotals::new(
            month,
            income_cents,
            expense_cents,
            transaction_count,
        ))
    }

    async fn category_totals_for_months(
        &self,
        user_id: UserId,
        category_id: CategoryId,
        months: &[Month],
    ) -> Result<Vec<CategoryMonthlyTotal>, MetricsRepositoryError> {
        let keys: Vec<String> = months.iter().map(|m| m.as_str()).collect();
        let rows = sqlx::query(
            "SELECT month, total_cents, transaction_count \
             FROM monthly_summaries \
             WHERE user_id = $1 AND category_id = $2 AND month = ANY($3)",
        )
        .bind(user_id.as_uuid())
        .bind(category_id.as_uuid())
        .bind(&keys)
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        rows.iter()
            .map(|row| {
                let month: String = row.try_get("month")?;
                let total_cents: i64 = row.try_get("total_cents")?;
                let transaction_count: i64 = row.try_get("transaction_count")?;
                Ok(CategoryMonthlyTotal::new(
                    decode(Month::parse(&month))?,
                    total_cents,
                    transaction_count,
                ))
            })
            .collect::<Result<Vec<_>, sqlx::Error>>()
            .map_err(|e| MetricsRepositoryError::Storage(e.to_string()))
    }
}

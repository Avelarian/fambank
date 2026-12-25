//! Postgres implementation of the [`MetricsRepository`] port (spec 002,
//! ticket T4).
//!
//! Reads only the pre-computed `monthly_summaries` table; the table is
//! maintained atomically by [`super::PgTransactionRepository`] on every
//! transaction create/delete, so the metrics endpoints never run live
//! `GROUP BY` queries over the transactions.

use async_trait::async_trait;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::domain::category::CategoryId;
use crate::domain::metrics::{
    CategoryMonthlyTotal, CategoryTotal, MetricsError, MetricsRepository, Month, MonthlyTotals,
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

fn metrics_error(err: sqlx::Error) -> MetricsError {
    MetricsError::Storage(err.to_string())
}

fn parse_category_id(uuid: Uuid) -> CategoryId {
    use std::str::FromStr;
    CategoryId::from_str(&uuid.to_string())
        .expect("a UUID from the database must parse as a CategoryId")
}

#[async_trait]
impl MetricsRepository for PgMetricsRepository {
    async fn spending_by_category(
        &self,
        user_id: UserId,
        month: Month,
    ) -> Result<Vec<CategoryTotal>, MetricsError> {
        let rows = sqlx::query(
            "SELECT category_id, total_cents, transaction_count \
             FROM monthly_summaries \
             WHERE user_id = $1 AND month = $2 AND category_id IS NOT NULL \
             ORDER BY total_cents ASC, category_id ASC",
        )
        .bind(user_id.as_uuid())
        .bind(month.as_str())
        .fetch_all(&self.pool)
        .await
        .map_err(metrics_error)?;
        Ok(rows
            .iter()
            .map(|row| {
                let category_uuid: Uuid = row.try_get("category_id").expect("category_id");
                CategoryTotal::new(
                    parse_category_id(category_uuid),
                    row.try_get("total_cents").expect("total_cents"),
                    row.try_get("transaction_count").expect("transaction_count"),
                )
            })
            .collect())
    }

    async fn totals_for_month(
        &self,
        user_id: UserId,
        month: Month,
    ) -> Result<MonthlyTotals, MetricsError> {
        let row = sqlx::query(
            "SELECT COALESCE(SUM(total_cents) FILTER (WHERE total_cents > 0), 0)::bigint \
                 AS income_cents, \
                    COALESCE(SUM(total_cents) FILTER (WHERE total_cents < 0), 0)::bigint \
                 AS expense_cents, \
                    COALESCE(SUM(transaction_count), 0)::bigint AS transaction_count \
             FROM monthly_summaries \
             WHERE user_id = $1 AND month = $2",
        )
        .bind(user_id.as_uuid())
        .bind(month.as_str())
        .fetch_one(&self.pool)
        .await
        .map_err(metrics_error)?;
        Ok(MonthlyTotals::new(
            row.try_get("income_cents").map_err(metrics_error)?,
            row.try_get("expense_cents").map_err(metrics_error)?,
            row.try_get("transaction_count").map_err(metrics_error)?,
        ))
    }

    async fn category_monthly_totals(
        &self,
        user_id: UserId,
        category_id: CategoryId,
        months: &[Month],
    ) -> Result<Vec<CategoryMonthlyTotal>, MetricsError> {
        let month_strings: Vec<String> = months.iter().map(|m| m.as_str()).collect();
        let rows = sqlx::query(
            "SELECT month, total_cents, transaction_count \
             FROM monthly_summaries \
             WHERE user_id = $1 AND category_id = $2 AND month = ANY($3) \
             ORDER BY month ASC",
        )
        .bind(user_id.as_uuid())
        .bind(category_id.as_uuid())
        .bind(&month_strings)
        .fetch_all(&self.pool)
        .await
        .map_err(metrics_error)?;
        rows.iter()
            .map(|row| {
                let month_text: String = row.try_get("month").map_err(metrics_error)?;
                let month = Month::parse(&month_text).map_err(|e| {
                    MetricsError::Storage(format!("invalid stored month '{month_text}': {e}"))
                })?;
                Ok(CategoryMonthlyTotal::new(
                    month,
                    row.try_get("total_cents").map_err(metrics_error)?,
                    row.try_get("transaction_count").map_err(metrics_error)?,
                ))
            })
            .collect()
    }
}

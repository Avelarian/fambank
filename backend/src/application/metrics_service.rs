//! The metrics application service (spec 002, ticket T4): authenticated,
//! per-user spending metrics read from the pre-computed `monthly_summaries`
//! table through the [`MetricsRepository`] port.
//!
//! All use cases accept an optional `YYYY-MM` month, defaulting to the
//! current month (from the [`Clock`] port):
//!
//! - `spending_by_category` — total per category for the month,
//! - `savings_rate` — income, expenses, net (€ and %) for the month,
//! - `monthly_overview` — income, expenses, net, transaction count,
//! - `category_trends` — monthly totals of one category over the last n
//!   months.
//!
//! The bearer token is verified first (any failure is a single
//! `Unauthorized` error so the endpoint does not leak *why* it failed).

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use crate::domain::category::{CategoryId, CategoryRepository};
use crate::domain::claims::Claims;
use crate::domain::metrics::{
    CategoryMonthlyTotal, CategorySpending, MetricsRepository, MetricsRepositoryError, Month,
    MonthlyTotals,
};
use crate::ports::{Clock, TokenIssuer};

/// Default number of months returned by `category_trends`.
pub const DEFAULT_TREND_MONTHS: u32 = 3;

/// Maximum number of months `category_trends` will return in one call.
pub const MAX_TREND_MONTHS: u32 = 60;

/// Savings rate of one month: income, expenses, net savings (€) and the
/// savings rate (% of income).
#[derive(Clone, Debug, PartialEq)]
pub struct SavingsRate {
    /// The month these numbers belong to.
    pub month: Month,
    /// Total income in cents.
    pub income_cents: i64,
    /// Total expenses in cents (positive magnitude).
    pub expense_cents: i64,
    /// Net savings in cents (income - expenses, signed).
    pub net_cents: i64,
    /// `net / income * 100`, rounded to two decimals; `None` when the month
    /// has no income (the rate is undefined, not 0%).
    pub savings_rate_percent: Option<f64>,
}

/// Monthly overview of one user: income, expenses, net and transaction count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthlyOverview {
    /// The month these numbers belong to.
    pub month: Month,
    /// Total income in cents.
    pub income_cents: i64,
    /// Total expenses in cents (positive magnitude).
    pub expense_cents: i64,
    /// Net savings in cents (income - expenses, signed).
    pub net_cents: i64,
    /// Number of transactions in the month.
    pub transaction_count: i64,
}

/// Errors the metrics service can return. Inbound adapters map these onto
/// HTTP status codes (400 / 401 / 404 / 500).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MetricsServiceError {
    /// The bearer token is missing, malformed, has a bad signature or is
    /// expired. A single variant so callers cannot distinguish the causes.
    Unauthorized,
    /// The request failed validation (bad month, category_id or months).
    Validation(String),
    /// No category with the given id exists.
    NotFound,
    /// An unexpected infrastructure failure.
    Storage(String),
}

impl fmt::Display for MetricsServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unauthorized => f.write_str("unauthorized"),
            Self::Validation(msg) => write!(f, "validation failed: {msg}"),
            Self::NotFound => f.write_str("category not found"),
            Self::Storage(msg) => write!(f, "internal error: {msg}"),
        }
    }
}

impl std::error::Error for MetricsServiceError {}

/// Maps a [`MetricsRepositoryError`] onto a [`MetricsServiceError`].
fn map_repo_error(err: MetricsRepositoryError) -> MetricsServiceError {
    match err {
        MetricsRepositoryError::NotFound => MetricsServiceError::NotFound,
        MetricsRepositoryError::Storage(msg) => MetricsServiceError::Storage(msg),
    }
}

/// The metrics service. Depends only on ports, held behind `Arc<dyn ...>`.
pub struct MetricsService {
    metrics: Arc<dyn MetricsRepository>,
    categories: Arc<dyn CategoryRepository>,
    tokens: Arc<dyn TokenIssuer>,
    clock: Arc<dyn Clock>,
}

impl MetricsService {
    /// Creates the service.
    pub fn new(
        metrics: Arc<dyn MetricsRepository>,
        categories: Arc<dyn CategoryRepository>,
        tokens: Arc<dyn TokenIssuer>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            metrics,
            categories,
            tokens,
            clock,
        }
    }

    /// Verifies a bearer token and returns its claims.
    ///
    /// Any verification failure (malformed, bad signature, expired) maps to
    /// the single [`MetricsServiceError::Unauthorized`] variant.
    pub fn authenticate(&self, token: &str) -> Result<Claims, MetricsServiceError> {
        let now = self.clock.now();
        self.tokens
            .verify(token, now)
            .map_err(|_| MetricsServiceError::Unauthorized)
    }

    /// Resolves the optional `YYYY-MM` wire value into a [`Month`],
    /// defaulting to the current month.
    fn resolve_month(&self, month: Option<&str>) -> Result<Month, MetricsServiceError> {
        match month {
            Some(raw) => {
                Month::parse(raw).map_err(|e| MetricsServiceError::Validation(e.to_string()))
            }
            None => Ok(Month::from_timestamp(self.clock.now())),
        }
    }

    /// Per-category totals of the authenticated user for the month
    /// (`YYYY-MM`, default: current month), biggest spending first.
    pub async fn spending_by_category(
        &self,
        token: &str,
        month: Option<&str>,
    ) -> Result<Vec<CategorySpending>, MetricsServiceError> {
        let claims = self.authenticate(token)?;
        let month = self.resolve_month(month)?;
        self.metrics
            .spending_by_category(claims.sub(), month)
            .await
            .map_err(map_repo_error)
    }

    /// Savings rate of the authenticated user for the month (`YYYY-MM`,
    /// default: current month): income, expenses, net savings in € and the
    /// savings rate as a percentage of the income.
    pub async fn savings_rate(
        &self,
        token: &str,
        month: Option<&str>,
    ) -> Result<SavingsRate, MetricsServiceError> {
        let claims = self.authenticate(token)?;
        let month = self.resolve_month(month)?;
        let totals = self
            .metrics
            .totals_for_month(claims.sub(), month)
            .await
            .map_err(map_repo_error)?;
        Ok(SavingsRate::from_totals(totals))
    }

    /// Monthly overview of the authenticated user for the month (`YYYY-MM`,
    /// default: current month): income, expenses, net and transaction count.
    pub async fn monthly_overview(
        &self,
        token: &str,
        month: Option<&str>,
    ) -> Result<MonthlyOverview, MetricsServiceError> {
        let claims = self.authenticate(token)?;
        let month = self.resolve_month(month)?;
        let totals = self
            .metrics
            .totals_for_month(claims.sub(), month)
            .await
            .map_err(map_repo_error)?;
        Ok(MonthlyOverview {
            month: totals.month(),
            income_cents: totals.income_cents(),
            expense_cents: totals.expense_cents(),
            net_cents: totals.net_cents(),
            transaction_count: totals.transaction_count(),
        })
    }

    /// Monthly totals of one category of the authenticated user over the
    /// last `months` months (default [`DEFAULT_TREND_MONTHS`]), ending at
    /// `month` (default: current month). The result has exactly `months`
    /// entries in chronological order; months without transactions are
    /// zero-filled.
    ///
    /// Returns [`MetricsServiceError::NotFound`] for an unknown category id
    /// and [`MetricsServiceError::Validation`] for a malformed id, a month
    /// count outside `1..=[MAX_TREND_MONTHS]` or a malformed month.
    pub async fn category_trends(
        &self,
        token: &str,
        category_id: &str,
        months: Option<u32>,
        month: Option<&str>,
    ) -> Result<Vec<CategoryMonthlyTotal>, MetricsServiceError> {
        let claims = self.authenticate(token)?;

        let category_id = CategoryId::from_str(category_id)
            .map_err(|e| MetricsServiceError::Validation(e.to_string()))?;
        if self
            .categories
            .find_by_id(category_id)
            .await
            .map_err(|e| MetricsServiceError::Storage(e.to_string()))?
            .is_none()
        {
            return Err(MetricsServiceError::NotFound);
        }

        let n = months.unwrap_or(DEFAULT_TREND_MONTHS);
        if n == 0 || n > MAX_TREND_MONTHS {
            return Err(MetricsServiceError::Validation(format!(
                "months must be between 1 and {MAX_TREND_MONTHS}, got {n}"
            )));
        }
        let end = self.resolve_month(month)?;

        // The last n months ending at `end`, oldest first.
        let window: Vec<Month> = (0..n).map(|i| end.previous(n - 1 - i)).collect();
        let stored = self
            .metrics
            .category_totals_for_months(claims.sub(), category_id, &window)
            .await
            .map_err(map_repo_error)?;

        Ok(window
            .iter()
            .map(|month| {
                stored
                    .iter()
                    .find(|row| row.month() == *month)
                    .cloned()
                    .unwrap_or_else(|| CategoryMonthlyTotal::new(*month, 0, 0))
            })
            .collect())
    }
}

impl SavingsRate {
    /// Builds the savings rate from the month's totals.
    pub fn from_totals(totals: MonthlyTotals) -> Self {
        let income_cents = totals.income_cents();
        let expense_cents = totals.expense_cents();
        let net_cents = totals.net_cents();
        let savings_rate_percent = if income_cents > 0 {
            let percent = net_cents as f64 / income_cents as f64 * 100.0;
            Some((percent * 100.0).round() / 100.0)
        } else {
            None
        };
        Self {
            month: totals.month(),
            income_cents,
            expense_cents,
            net_cents,
            savings_rate_percent,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn savings_rate_computes_net_and_percent() {
        let totals = MonthlyTotals::new(Month::new(2023, 11).unwrap(), 100_000, 22_75, 4);
        let rate = SavingsRate::from_totals(totals);
        assert_eq!(rate.income_cents, 100_000);
        assert_eq!(rate.expense_cents, 2_275);
        assert_eq!(rate.net_cents, 97_725);
        let percent = rate.savings_rate_percent.expect("income > 0");
        assert!((percent - 97.725).abs() < 0.01, "got {percent}");
    }

    #[test]
    fn savings_rate_percent_is_none_without_income() {
        let totals = MonthlyTotals::new(Month::new(2023, 11).unwrap(), 0, 300, 1);
        let rate = SavingsRate::from_totals(totals);
        assert_eq!(rate.net_cents, -300);
        assert_eq!(rate.savings_rate_percent, None);
    }

    #[test]
    fn savings_rate_percent_handles_a_full_save_and_an_overspend() {
        let full =
            SavingsRate::from_totals(MonthlyTotals::new(Month::new(2023, 11).unwrap(), 500, 0, 1));
        assert_eq!(full.savings_rate_percent, Some(100.0));

        let overspend = SavingsRate::from_totals(MonthlyTotals::new(
            Month::new(2023, 11).unwrap(),
            500,
            750,
            2,
        ));
        let percent = overspend.savings_rate_percent.unwrap();
        assert!((percent - (-50.0)).abs() < 0.001, "got {percent}");
    }
}

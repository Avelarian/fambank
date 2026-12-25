//! Metrics domain types (spec 002, ticket T4): the [`Month`] period key, the
//! read models computed from the pre-computed `monthly_summaries` table
//! ([`CategorySpending`], [`MonthlyTotals`], [`CategoryMonthlyTotal`]) and the
//! [`MetricsRepository`] outbound port the metrics endpoints read through.
//!
//! The summary rows themselves are maintained atomically by the transaction
//! repository on every transaction create/delete; this module only reads
//! them.

use std::fmt;
use std::str::FromStr;

use async_trait::async_trait;
use chrono::{DateTime, Datelike, NaiveDate};

use crate::domain::category::{CategoryId, CategoryType};
use crate::domain::user::UserId;

/// A calendar month, the period key of the monthly summaries (`YYYY-MM`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Month {
    year: i32,
    month: u32,
}

impl Month {
    /// Builds a month from a year and a 1-based month number.
    pub fn new(year: i32, month: u32) -> Result<Self, MonthParseError> {
        if !(1..=12).contains(&month) {
            return Err(MonthParseError);
        }
        Ok(Self { year, month })
    }

    /// Parses a strict `YYYY-MM` string (zero-padded, month 01..=12).
    pub fn parse(value: &str) -> Result<Self, MonthParseError> {
        let well_formed = value.len() == 7
            && value.as_bytes()[4] == b'-'
            && value
                .bytes()
                .enumerate()
                .all(|(i, b)| i == 4 || b.is_ascii_digit());
        if !well_formed {
            return Err(MonthParseError);
        }
        let year: i32 = value[..4].parse().map_err(|_| MonthParseError)?;
        let month: u32 = value[5..].parse().map_err(|_| MonthParseError)?;
        Self::new(year, month)
    }

    /// The month a transaction date falls into.
    pub fn from_date(date: NaiveDate) -> Self {
        Self {
            year: date.year(),
            month: date.month(),
        }
    }

    /// The month containing the given unix timestamp (seconds, UTC).
    pub fn from_timestamp(unix_seconds: u64) -> Self {
        let Some(dt) = DateTime::from_timestamp(unix_seconds as i64, 0) else {
            // Out-of-range timestamps clamp to the earliest representable
            // month; metrics for them are empty anyway.
            return Self::from_date(NaiveDate::MIN);
        };
        Self::from_date(dt.naive_utc().date())
    }

    /// The month `n` months before this one (n = 0 is this month).
    pub fn previous(&self, n: u32) -> Self {
        let total = self.year as i64 * 12 + (self.month as i64 - 1) - n as i64;
        Self {
            year: total.div_euclid(12) as i32,
            month: (total.rem_euclid(12) + 1) as u32,
        }
    }

    /// The year.
    pub fn year(&self) -> i32 {
        self.year
    }

    /// The 1-based month number.
    pub fn month(&self) -> u32 {
        self.month
    }

    /// The `YYYY-MM` key used in storage and on the wire.
    pub fn as_str(&self) -> String {
        format!("{:04}-{:02}", self.year, self.month)
    }
}

impl fmt::Display for Month {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_str())
    }
}

impl FromStr for Month {
    type Err = MonthParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// Error returned when parsing a [`Month`] from a string fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonthParseError;

impl fmt::Display for MonthParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid month: expected YYYY-MM with month 01-12")
    }
}

impl std::error::Error for MonthParseError {}

/// Total spent (or earned) in one category during one month, as read from
/// the `monthly_summaries` table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategorySpending {
    category_id: CategoryId,
    category_name: String,
    category_type: CategoryType,
    total_cents: i64,
    transaction_count: i64,
}

impl CategorySpending {
    /// Builds a spending row.
    pub fn new(
        category_id: CategoryId,
        category_name: String,
        category_type: CategoryType,
        total_cents: i64,
        transaction_count: i64,
    ) -> Self {
        Self {
            category_id,
            category_name,
            category_type,
            total_cents,
            transaction_count,
        }
    }

    /// The category id.
    pub fn category_id(&self) -> CategoryId {
        self.category_id
    }

    /// The category name (joined from `categories`).
    pub fn category_name(&self) -> &str {
        &self.category_name
    }

    /// Whether the category is income or expense.
    pub fn category_type(&self) -> CategoryType {
        self.category_type
    }

    /// The signed total in cents (negative = money spent).
    pub fn total_cents(&self) -> i64 {
        self.total_cents
    }

    /// How many transactions went into this row.
    pub fn transaction_count(&self) -> i64 {
        self.transaction_count
    }
}

/// Income/expense totals of one user in one month, summed over all summary
/// rows of that month (including the uncategorized NULL-category row).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthlyTotals {
    month: Month,
    income_cents: i64,
    expense_cents: i64,
    transaction_count: i64,
}

impl MonthlyTotals {
    /// Builds monthly totals. `expense_cents` is the positive magnitude of
    /// the expenses.
    pub fn new(
        month: Month,
        income_cents: i64,
        expense_cents: i64,
        transaction_count: i64,
    ) -> Self {
        Self {
            month,
            income_cents,
            expense_cents,
            transaction_count,
        }
    }

    /// The month these totals belong to.
    pub fn month(&self) -> Month {
        self.month
    }

    /// Total income in cents (positive).
    pub fn income_cents(&self) -> i64 {
        self.income_cents
    }

    /// Total expenses in cents (positive magnitude).
    pub fn expense_cents(&self) -> i64 {
        self.expense_cents
    }

    /// Net savings: income - expenses (signed).
    pub fn net_cents(&self) -> i64 {
        self.income_cents - self.expense_cents
    }

    /// Number of transactions in the month.
    pub fn transaction_count(&self) -> i64 {
        self.transaction_count
    }
}

/// The total of one category in one month (a single point of a category
/// trend).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategoryMonthlyTotal {
    month: Month,
    total_cents: i64,
    transaction_count: i64,
}

impl CategoryMonthlyTotal {
    /// Builds a trend point.
    pub fn new(month: Month, total_cents: i64, transaction_count: i64) -> Self {
        Self {
            month,
            total_cents,
            transaction_count,
        }
    }

    /// The month of this point.
    pub fn month(&self) -> Month {
        self.month
    }

    /// The signed total in cents (negative = money spent).
    pub fn total_cents(&self) -> i64 {
        self.total_cents
    }

    /// How many transactions went into this point.
    pub fn transaction_count(&self) -> i64 {
        self.transaction_count
    }
}

/// Errors a metrics repository can return.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MetricsRepositoryError {
    /// No row matched the query.
    NotFound,
    /// Any other storage failure.
    Storage(String),
}

impl fmt::Display for MetricsRepositoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("not found"),
            Self::Storage(msg) => write!(f, "storage error: {msg}"),
        }
    }
}

impl std::error::Error for MetricsRepositoryError {}

/// Read-only persistence port for the pre-computed monthly summaries.
///
/// The rows are written atomically by the transaction repository on every
/// transaction create/delete; metrics only ever read them here (no live
/// `GROUP BY` over `transactions`).
#[async_trait]
pub trait MetricsRepository: Send + Sync {
    /// Per-category totals of `user_id` for `month`, uncategorized (NULL
    /// category) rows excluded. Ordered by total ascending (biggest spending
    /// first).
    async fn spending_by_category(
        &self,
        user_id: UserId,
        month: Month,
    ) -> Result<Vec<CategorySpending>, MetricsRepositoryError>;

    /// Income/expense totals and transaction count of `user_id` for `month`,
    /// including uncategorized transactions.
    async fn totals_for_month(
        &self,
        user_id: UserId,
        month: Month,
    ) -> Result<MonthlyTotals, MetricsRepositoryError>;

    /// The totals of `category_id` for each of the given `months` (only the
    /// months with summary rows are returned; callers zero-fill the rest).
    async fn category_totals_for_months(
        &self,
        user_id: UserId,
        category_id: CategoryId,
        months: &[Month],
    ) -> Result<Vec<CategoryMonthlyTotal>, MetricsRepositoryError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_parses_strict_yyyy_mm() {
        assert_eq!(
            Month::parse("2025-03").unwrap(),
            Month::new(2025, 3).unwrap()
        );
        assert_eq!(Month::parse("0001-01").unwrap().as_str(), "0001-01");
        for bad in [
            "2025-3",
            "2025-003",
            "25-03",
            "2025-00",
            "2025-13",
            "2025/03",
            "2025-03-01",
            "",
            "abcd-ef",
        ] {
            assert!(Month::parse(bad).is_err(), "{bad} must be rejected");
        }
    }

    #[test]
    fn month_from_date_and_timestamp() {
        let date = NaiveDate::from_ymd_opt(2023, 11, 14).unwrap();
        assert_eq!(Month::from_date(date).as_str(), "2023-11");
        // 1_700_000_000 = 2023-11-14T22:13:20Z.
        assert_eq!(Month::from_timestamp(1_700_000_000).as_str(), "2023-11");
        assert_eq!(Month::from_timestamp(0).as_str(), "1970-01");
    }

    #[test]
    fn month_previous_walks_backwards_across_year_boundaries() {
        let nov = Month::new(2023, 11).unwrap();
        assert_eq!(nov.previous(0).as_str(), "2023-11");
        assert_eq!(nov.previous(1).as_str(), "2023-10");
        assert_eq!(nov.previous(10).as_str(), "2023-01");
        assert_eq!(nov.previous(11).as_str(), "2022-12");
        assert_eq!(nov.previous(12).as_str(), "2022-11");
        let jan = Month::new(2024, 1).unwrap();
        assert_eq!(jan.previous(1).as_str(), "2023-12");
    }

    #[test]
    fn monthly_totals_net_is_income_minus_expenses() {
        let totals = MonthlyTotals::new(Month::new(2025, 3).unwrap(), 100_000, 22_75, 4);
        assert_eq!(totals.net_cents(), 97_725);
    }
}

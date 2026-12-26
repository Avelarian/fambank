//! Metrics domain types (spec 002, ticket T4): the [`Month`] value object,
//! the read models behind the metrics endpoints and the read-only
//! [`MetricsRepository`] outbound port.
//!
//! The metrics endpoints never run live `GROUP BY` queries over the
//! transactions; they read the pre-computed `monthly_summaries` table
//! through this port.

use std::fmt;
use std::str::FromStr;

use async_trait::async_trait;
use chrono::{Datelike, NaiveDate};

use crate::domain::category::CategoryId;
use crate::domain::user::UserId;

/// A calendar month, e.g. `2025-03`. Wire format: `YYYY-MM`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Month {
    year: i32,
    month: u32,
}

/// Error returned when parsing a [`Month`] from a string fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthParseError;

impl fmt::Display for MonthParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid month: expected YYYY-MM")
    }
}

impl std::error::Error for MonthParseError {}

impl Month {
    /// Creates a month from a year and a 1-based month number.
    pub fn new(year: i32, month: u32) -> Result<Self, MonthParseError> {
        if !(1..=12).contains(&month) {
            return Err(MonthParseError);
        }
        Ok(Self { year, month })
    }

    /// Parses a strict `YYYY-MM` string (zero-padded, exactly 7 chars).
    pub fn parse(value: &str) -> Result<Self, MonthParseError> {
        let well_formed = value.len() == 7
            && value.bytes().enumerate().all(|(i, b)| match i {
                4 => b == b'-',
                _ => b.is_ascii_digit(),
            });
        if !well_formed {
            return Err(MonthParseError);
        }
        let year: i32 = value[0..4].parse().map_err(|_| MonthParseError)?;
        let month: u32 = value[5..7].parse().map_err(|_| MonthParseError)?;
        Self::new(year, month)
    }

    /// The month containing the given date.
    pub fn from_date(date: NaiveDate) -> Self {
        Self {
            year: date.year(),
            month: date.month(),
        }
    }

    /// The month containing the given unix timestamp (seconds, UTC).
    pub fn from_timestamp(unix_secs: u64) -> Self {
        let datetime = chrono::DateTime::from_timestamp(unix_secs as i64, 0)
            .expect("unix timestamps in u64 seconds must be representable");
        Self::from_date(datetime.date_naive())
    }

    /// The month `n` months before this one (n = 0 returns this month).
    pub fn previous(&self, n: u32) -> Self {
        let absolute = self.year as i64 * 12 + (self.month as i64 - 1) - n as i64;
        Self {
            year: absolute.div_euclid(12) as i32,
            month: absolute.rem_euclid(12) as u32 + 1,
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

    /// The wire representation, `YYYY-MM`.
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

/// Total for one category in one month, as stored in `monthly_summaries`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategoryTotal {
    category_id: CategoryId,
    total_cents: i64,
    transaction_count: i64,
}

impl CategoryTotal {
    /// Creates a category total.
    pub fn new(category_id: CategoryId, total_cents: i64, transaction_count: i64) -> Self {
        Self {
            category_id,
            total_cents,
            transaction_count,
        }
    }

    /// The category the total belongs to.
    pub fn category_id(&self) -> CategoryId {
        self.category_id
    }

    /// The signed total in cents (negative for expenses).
    pub fn total_cents(&self) -> i64 {
        self.total_cents
    }

    /// How many transactions went into the total.
    pub fn transaction_count(&self) -> i64 {
        self.transaction_count
    }
}

/// Income/expense totals of one user in one month.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MonthlyTotals {
    income_cents: i64,
    expense_cents: i64,
    transaction_count: i64,
}

impl MonthlyTotals {
    /// Creates monthly totals. `expense_cents` is the signed (negative) sum.
    pub fn new(income_cents: i64, expense_cents: i64, transaction_count: i64) -> Self {
        Self {
            income_cents,
            expense_cents,
            transaction_count,
        }
    }

    /// Sum of the positive amounts, in cents.
    pub fn income_cents(&self) -> i64 {
        self.income_cents
    }

    /// Signed sum of the negative amounts, in cents (<= 0).
    pub fn expense_cents(&self) -> i64 {
        self.expense_cents
    }

    /// Income + expenses, in cents.
    pub fn net_cents(&self) -> i64 {
        self.income_cents + self.expense_cents
    }

    /// How many transactions went into the totals.
    pub fn transaction_count(&self) -> i64 {
        self.transaction_count
    }
}

/// Total for one category in one specific month (a trend data point).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategoryMonthlyTotal {
    month: Month,
    total_cents: i64,
    transaction_count: i64,
}

impl CategoryMonthlyTotal {
    /// Creates a trend data point.
    pub fn new(month: Month, total_cents: i64, transaction_count: i64) -> Self {
        Self {
            month,
            total_cents,
            transaction_count,
        }
    }

    /// The month of the data point.
    pub fn month(&self) -> Month {
        self.month
    }

    /// The signed total in cents for that month.
    pub fn total_cents(&self) -> i64 {
        self.total_cents
    }

    /// How many transactions went into the total.
    pub fn transaction_count(&self) -> i64 {
        self.transaction_count
    }
}

/// Errors a metrics repository can return.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MetricsError {
    /// Any storage failure.
    Storage(String),
}

impl fmt::Display for MetricsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(msg) => write!(f, "storage error: {msg}"),
        }
    }
}

impl std::error::Error for MetricsError {}

/// Read-only persistence port for the pre-computed monthly summaries.
///
/// Implementations only read the `monthly_summaries` table; the table is
/// maintained atomically by the transaction repository on every
/// create/delete.
#[async_trait]
pub trait MetricsRepository: Send + Sync {
    /// Per-category totals for `user_id` in `month`, biggest spending first
    /// (expense totals are negative, so ascending `total_cents`).
    async fn spending_by_category(
        &self,
        user_id: UserId,
        month: Month,
    ) -> Result<Vec<CategoryTotal>, MetricsError>;

    /// Income/expense totals for `user_id` in `month` (includes uncategorized
    /// transactions in the totals and the count).
    async fn totals_for_month(
        &self,
        user_id: UserId,
        month: Month,
    ) -> Result<MonthlyTotals, MetricsError>;

    /// Monthly totals for `user_id` + `category_id` restricted to `months`.
    /// Months without a summary row are simply absent from the result; the
    /// service zero-fills them.
    async fn category_monthly_totals(
        &self,
        user_id: UserId,
        category_id: CategoryId,
        months: &[Month],
    ) -> Result<Vec<CategoryMonthlyTotal>, MetricsError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_parse_accepts_strict_yyyy_mm() {
        let month = Month::parse("2025-03").unwrap();
        assert_eq!(month.year(), 2025);
        assert_eq!(month.month(), 3);
        assert_eq!(month.as_str(), "2025-03");
        assert_eq!(month.to_string(), "2025-03");
        assert_eq!(Month::parse("2025-12").unwrap().as_str(), "2025-12");
        assert_eq!(Month::parse("0001-01").unwrap().year(), 1);
    }

    #[test]
    fn month_parse_rejects_malformed_input() {
        for bad in [
            "",
            "2025-3",
            "2025-003",
            "2025-00",
            "2025-13",
            "2025/03",
            "abcd-ef",
            "2025-03-01",
            " 2025-03",
        ] {
            assert!(Month::parse(bad).is_err(), "{bad} must be rejected");
        }
    }

    #[test]
    fn month_from_date_uses_the_dates_year_and_month() {
        let date = NaiveDate::from_ymd_opt(2025, 3, 31).unwrap();
        assert_eq!(Month::from_date(date), Month::new(2025, 3).unwrap());
    }

    #[test]
    fn month_from_timestamp_is_utc_based() {
        // 1_700_000_000 = 2023-11-14T22:13:20Z.
        assert_eq!(Month::from_timestamp(1_700_000_000).as_str(), "2023-11");
        // 0 = 1970-01-01T00:00:00Z.
        assert_eq!(Month::from_timestamp(0).as_str(), "1970-01");
    }

    #[test]
    fn month_previous_walks_back_across_year_boundaries() {
        let march = Month::new(2025, 3).unwrap();
        assert_eq!(march.previous(0), march);
        assert_eq!(march.previous(1).as_str(), "2025-02");
        assert_eq!(march.previous(2).as_str(), "2025-01");
        assert_eq!(march.previous(3).as_str(), "2024-12");
        assert_eq!(march.previous(13).as_str(), "2024-02");
        assert_eq!(Month::new(2025, 1).unwrap().previous(1).as_str(), "2024-12");
    }

    #[test]
    fn monthly_totals_net_is_income_plus_expense() {
        let totals = MonthlyTotals::new(10_000, -1_875, 3);
        assert_eq!(totals.income_cents(), 10_000);
        assert_eq!(totals.expense_cents(), -1_875);
        assert_eq!(totals.net_cents(), 8_125);
        assert_eq!(totals.transaction_count(), 3);
        assert_eq!(MonthlyTotals::default().net_cents(), 0);
    }
}

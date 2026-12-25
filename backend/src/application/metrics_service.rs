//! The metrics application service: authenticated, per-user spending
//! metrics read from the pre-computed `monthly_summaries` table
//! (spec 002, ticket T4).
//!
//! Orchestrates the [`MetricsRepository`], [`CategoryRepository`],
//! [`TokenIssuer`] and [`Clock`] ports. The bearer token is verified first
//! (any failure is a single `Unauthorized` error so the endpoint does not
//! leak *why* it failed), then the use case runs, scoped to the token
//! subject:
//!
//! - `spending_by_category` - per-category totals for a month,
//! - `savings_rate` - income, expenses, net savings (cents + percent),
//! - `monthly_overview` - income, expenses, net and transaction count,
//! - `category_trends` - monthly totals for one category over the last n
//!   months, zero-filled.
//!
//! All endpoints accept an optional `month` (`YYYY-MM`) which defaults to
//! the current month according to the [`Clock`].

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use crate::domain::category::{CategoryId, CategoryName, CategoryRepository, CategoryType};
use crate::domain::claims::Claims;
use crate::domain::metrics::{CategoryMonthlyTotal, MetricsRepository, Month, MonthlyTotals};
use crate::domain::transaction::Money;
use crate::ports::{Clock, TokenIssuer};

/// Default number of months in a category trend.
pub const DEFAULT_TREND_MONTHS: u32 = 3;

/// Maximum number of months in a category trend.
pub const MAX_TREND_MONTHS: u32 = 60;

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

/// One category's total for a month, enriched with the category's name and
/// type (resolved through the [`CategoryRepository`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategorySpending {
    category_id: CategoryId,
    name: CategoryName,
    category_type: CategoryType,
    total_cents: i64,
    transaction_count: i64,
}

impl CategorySpending {
    /// The category id.
    pub fn category_id(&self) -> CategoryId {
        self.category_id
    }

    /// The category name.
    pub fn name(&self) -> &CategoryName {
        &self.name
    }

    /// Whether the category is for income or expenses.
    pub fn category_type(&self) -> CategoryType {
        self.category_type
    }

    /// The signed total in cents (negative for expenses).
    pub fn total_cents(&self) -> i64 {
        self.total_cents
    }

    /// The total as a [`Money`] amount.
    pub fn amount(&self) -> Money {
        Money::from_cents(self.total_cents)
    }

    /// How many transactions went into the total.
    pub fn transaction_count(&self) -> i64 {
        self.transaction_count
    }
}

/// Savings rate for one month: income, expenses, net savings and the
/// savings rate in percent (net / income * 100, rounded to 2 decimals;
/// `None` when the month has no income).
#[derive(Clone, Debug, PartialEq)]
pub struct SavingsRate {
    month: Month,
    totals: MonthlyTotals,
    savings_rate_percent: Option<f64>,
}

impl SavingsRate {
    /// The month the rate is for.
    pub fn month(&self) -> Month {
        self.month
    }

    /// The underlying income/expense totals.
    pub fn totals(&self) -> MonthlyTotals {
        self.totals
    }

    /// Net savings in cents (income + expenses).
    pub fn net_cents(&self) -> i64 {
        self.totals.net_cents()
    }

    /// Net savings as a [`Money`] amount.
    pub fn net(&self) -> Money {
        Money::from_cents(self.net_cents())
    }

    /// The savings rate in percent, or `None` when there was no income.
    pub fn savings_rate_percent(&self) -> Option<f64> {
        self.savings_rate_percent
    }
}

/// Monthly overview: income, expenses, net and transaction count for one
/// month.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthlyOverview {
    month: Month,
    totals: MonthlyTotals,
}

impl MonthlyOverview {
    /// The month the overview is for.
    pub fn month(&self) -> Month {
        self.month
    }

    /// The underlying income/expense totals.
    pub fn totals(&self) -> MonthlyTotals {
        self.totals
    }

    /// Net (income + expenses) in cents.
    pub fn net_cents(&self) -> i64 {
        self.totals.net_cents()
    }

    /// Net as a [`Money`] amount.
    pub fn net(&self) -> Money {
        Money::from_cents(self.net_cents())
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

    /// Resolves the optional `month` query parameter: `None` means the
    /// current month according to the clock, `Some` must be strict `YYYY-MM`.
    fn resolve_month(&self, month: Option<&str>) -> Result<Month, MetricsServiceError> {
        match month {
            None => Ok(Month::from_timestamp(self.clock.now())),
            Some(raw) => Month::parse(raw).map_err(|_| {
                MetricsServiceError::Validation(format!("invalid month '{raw}': expected YYYY-MM"))
            }),
        }
    }

    /// Per-category totals for the authenticated user in `month` (defaults
    /// to the current month), biggest spending first.
    pub async fn spending_by_category(
        &self,
        token: &str,
        month: Option<&str>,
    ) -> Result<Vec<CategorySpending>, MetricsServiceError> {
        let claims = self.authenticate(token)?;
        let month = self.resolve_month(month)?;

        let totals = self
            .metrics
            .spending_by_category(claims.sub(), month)
            .await
            .map_err(|e| MetricsServiceError::Storage(e.to_string()))?;

        let mut spending = Vec::with_capacity(totals.len());
        for total in totals {
            // Summary rows cascade away when their category is deleted, so
            // the category should always resolve; skip it defensively if it
            // does not.
            if let Some(category) = self
                .categories
                .find_by_id(total.category_id())
                .await
                .map_err(|e| MetricsServiceError::Storage(e.to_string()))?
            {
                spending.push(CategorySpending {
                    category_id: total.category_id(),
                    name: category.name().clone(),
                    category_type: category.category_type(),
                    total_cents: total.total_cents(),
                    transaction_count: total.transaction_count(),
                });
            }
        }
        Ok(spending)
    }

    /// Savings rate for the authenticated user in `month` (defaults to the
    /// current month).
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
            .map_err(|e| MetricsServiceError::Storage(e.to_string()))?;

        let savings_rate_percent = if totals.income_cents() > 0 {
            let percent = totals.net_cents() as f64 / totals.income_cents() as f64 * 100.0;
            Some((percent * 100.0).round() / 100.0)
        } else {
            None
        };

        Ok(SavingsRate {
            month,
            totals,
            savings_rate_percent,
        })
    }

    /// Monthly overview for the authenticated user in `month` (defaults to
    /// the current month).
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
            .map_err(|e| MetricsServiceError::Storage(e.to_string()))?;

        Ok(MonthlyOverview { month, totals })
    }

    /// Monthly totals for `category_id` over the last `months` months
    /// (default [`DEFAULT_TREND_MONTHS`], at most [`MAX_TREND_MONTHS`]),
    /// ending at `month` (defaults to the current month). The result has
    /// exactly `months` entries in chronological order, zero-filled for
    /// months without transactions.
    ///
    /// Returns [`MetricsServiceError::NotFound`] for an unknown category id
    /// and [`MetricsServiceError::Validation`] for a malformed id or month
    /// count.
    pub async fn category_trends(
        &self,
        token: &str,
        category_id: &str,
        months: Option<u32>,
        month: Option<&str>,
    ) -> Result<Vec<CategoryMonthlyTotal>, MetricsServiceError> {
        let claims = self.authenticate(token)?;
        let month = self.resolve_month(month)?;

        let category_id = CategoryId::from_str(category_id)
            .map_err(|e| MetricsServiceError::Validation(e.to_string()))?;
        let months = months.unwrap_or(DEFAULT_TREND_MONTHS);
        if months == 0 || months > MAX_TREND_MONTHS {
            return Err(MetricsServiceError::Validation(format!(
                "months must be between 1 and {MAX_TREND_MONTHS}"
            )));
        }
        if self
            .categories
            .find_by_id(category_id)
            .await
            .map_err(|e| MetricsServiceError::Storage(e.to_string()))?
            .is_none()
        {
            return Err(MetricsServiceError::NotFound);
        }

        // The window ends at `month` and spans `months` months backwards.
        let window: Vec<Month> = (0..months).rev().map(|back| month.previous(back)).collect();
        let stored = self
            .metrics
            .category_monthly_totals(claims.sub(), category_id, &window)
            .await
            .map_err(|e| MetricsServiceError::Storage(e.to_string()))?;

        let mut by_month: std::collections::HashMap<Month, CategoryMonthlyTotal> = stored
            .into_iter()
            .map(|point| (point.month(), point))
            .collect();
        Ok(window
            .into_iter()
            .map(|m| {
                by_month
                    .remove(&m)
                    .unwrap_or_else(|| CategoryMonthlyTotal::new(m, 0, 0))
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::category::{Category, CategoryName, CategoryRepositoryError, CategoryType};
    use crate::domain::metrics::{CategoryTotal, MetricsError};
    use crate::domain::user::UserId;
    use async_trait::async_trait;
    use std::collections::HashMap;
    use std::sync::Mutex;

    const NOW: u64 = 1_700_000_000; // 2023-11-14T22:13:20Z

    struct FixedClock;

    impl Clock for FixedClock {
        fn now(&self) -> u64 {
            NOW
        }
    }

    struct StubTokens;

    impl TokenIssuer for StubTokens {
        fn issue(&self, _claims: &Claims) -> Result<String, crate::ports::TokenError> {
            Ok("token".to_string())
        }

        fn verify(&self, token: &str, _now: u64) -> Result<Claims, crate::ports::TokenError> {
            if token == "valid" {
                Ok(Claims::for_user(
                    UserId::new(),
                    crate::domain::user::Email::new("m@example.com").unwrap(),
                    NOW,
                    3600,
                ))
            } else {
                Err(crate::ports::TokenError::Invalid)
            }
        }
    }

    struct StubCategories {
        categories: Mutex<HashMap<CategoryId, Category>>,
    }

    impl StubCategories {
        fn seeded() -> Self {
            let food = Category::reconstitute(
                CategoryId::from_str("00000000-0000-0000-0000-000000000001").unwrap(),
                CategoryName::new("Food").unwrap(),
                CategoryType::Expense,
                true,
                0,
            );
            let salary = Category::reconstitute(
                CategoryId::from_str("00000000-0000-0000-0000-000000000009").unwrap(),
                CategoryName::new("Salary").unwrap(),
                CategoryType::Income,
                true,
                0,
            );
            Self {
                categories: Mutex::new(HashMap::from([(food.id(), food), (salary.id(), salary)])),
            }
        }
    }

    #[async_trait]
    impl CategoryRepository for StubCategories {
        async fn save(&self, _category: &Category) -> Result<(), CategoryRepositoryError> {
            Err(CategoryRepositoryError::Storage("unused".to_string()))
        }

        async fn find_by_id(
            &self,
            id: CategoryId,
        ) -> Result<Option<Category>, CategoryRepositoryError> {
            Ok(self.categories.lock().unwrap().get(&id).cloned())
        }

        async fn find_by_name(
            &self,
            _name: &CategoryName,
        ) -> Result<Option<Category>, CategoryRepositoryError> {
            Ok(None)
        }

        async fn list_all(&self) -> Result<Vec<Category>, CategoryRepositoryError> {
            Ok(self.categories.lock().unwrap().values().cloned().collect())
        }

        async fn update(&self, _category: &Category) -> Result<(), CategoryRepositoryError> {
            Err(CategoryRepositoryError::NotFound)
        }

        async fn delete(&self, _id: CategoryId) -> Result<(), CategoryRepositoryError> {
            Err(CategoryRepositoryError::NotFound)
        }
    }

    struct StubMetrics {
        spending: Mutex<Vec<CategoryTotal>>,
        totals: Mutex<MonthlyTotals>,
        trends: Mutex<Vec<CategoryMonthlyTotal>>,
    }

    impl StubMetrics {
        fn empty() -> Self {
            Self {
                spending: Mutex::new(Vec::new()),
                totals: Mutex::new(MonthlyTotals::default()),
                trends: Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait]
    impl MetricsRepository for StubMetrics {
        async fn spending_by_category(
            &self,
            _user_id: UserId,
            _month: Month,
        ) -> Result<Vec<CategoryTotal>, MetricsError> {
            Ok(self.spending.lock().unwrap().clone())
        }

        async fn totals_for_month(
            &self,
            _user_id: UserId,
            _month: Month,
        ) -> Result<MonthlyTotals, MetricsError> {
            Ok(*self.totals.lock().unwrap())
        }

        async fn category_monthly_totals(
            &self,
            _user_id: UserId,
            _category_id: CategoryId,
            months: &[Month],
        ) -> Result<Vec<CategoryMonthlyTotal>, MetricsError> {
            let trends = self.trends.lock().unwrap().clone();
            Ok(trends
                .into_iter()
                .filter(|point| months.contains(&point.month()))
                .collect())
        }
    }

    fn food_id() -> CategoryId {
        CategoryId::from_str("00000000-0000-0000-0000-000000000001").unwrap()
    }

    fn service(metrics: Arc<StubMetrics>) -> MetricsService {
        MetricsService::new(
            metrics,
            Arc::new(StubCategories::seeded()),
            Arc::new(StubTokens),
            Arc::new(FixedClock),
        )
    }

    #[tokio::test]
    async fn invalid_tokens_are_unauthorized_on_every_use_case() {
        let service = service(Arc::new(StubMetrics::empty()));
        assert_eq!(
            service.spending_by_category("bad", None).await,
            Err(MetricsServiceError::Unauthorized)
        );
        assert_eq!(
            service.savings_rate("bad", None).await,
            Err(MetricsServiceError::Unauthorized)
        );
        assert_eq!(
            service.monthly_overview("bad", None).await,
            Err(MetricsServiceError::Unauthorized)
        );
        assert_eq!(
            service
                .category_trends("bad", &food_id().to_string(), None, None)
                .await,
            Err(MetricsServiceError::Unauthorized)
        );
    }

    #[tokio::test]
    async fn malformed_months_are_validation_errors() {
        let service = service(Arc::new(StubMetrics::empty()));
        for bad in ["2023-13", "2023-1", "nope", "2023-11-01"] {
            assert!(matches!(
                service.savings_rate("valid", Some(bad)).await,
                Err(MetricsServiceError::Validation(_))
            ));
        }
    }

    #[tokio::test]
    async fn the_month_defaults_to_the_current_month_of_the_clock() {
        let service = service(Arc::new(StubMetrics::empty()));
        let overview = service.monthly_overview("valid", None).await.unwrap();
        assert_eq!(overview.month().as_str(), "2023-11");
        let overview = service
            .monthly_overview("valid", Some("2024-02"))
            .await
            .unwrap();
        assert_eq!(overview.month().as_str(), "2024-02");
    }

    #[tokio::test]
    async fn savings_rate_percent_is_none_without_income() {
        let metrics = Arc::new(StubMetrics::empty());
        *metrics.totals.lock().unwrap() = MonthlyTotals::new(0, -1550, 1);
        let service = service(metrics);
        let rate = service.savings_rate("valid", None).await.unwrap();
        assert_eq!(rate.net_cents(), -1550);
        assert_eq!(rate.savings_rate_percent(), None);
    }

    #[tokio::test]
    async fn savings_rate_percent_is_rounded_to_two_decimals() {
        let metrics = Arc::new(StubMetrics::empty());
        *metrics.totals.lock().unwrap() = MonthlyTotals::new(3000, -1000, 2);
        let service = service(metrics);
        let rate = service.savings_rate("valid", None).await.unwrap();
        assert_eq!(rate.net_cents(), 2000);
        assert_eq!(rate.savings_rate_percent(), Some(66.67));
    }

    #[tokio::test]
    async fn spending_by_category_enriches_totals_with_name_and_type() {
        let metrics = Arc::new(StubMetrics::empty());
        metrics
            .spending
            .lock()
            .unwrap()
            .push(CategoryTotal::new(food_id(), -1550, 2));
        let service = service(metrics);
        let spending = service.spending_by_category("valid", None).await.unwrap();
        assert_eq!(spending.len(), 1);
        assert_eq!(spending[0].name().as_str(), "Food");
        assert_eq!(spending[0].category_type(), CategoryType::Expense);
        assert_eq!(spending[0].total_cents(), -1550);
        assert_eq!(spending[0].amount(), Money::from_cents(-1550));
        assert_eq!(spending[0].transaction_count(), 2);
    }

    #[tokio::test]
    async fn category_trends_zero_fills_the_window_in_chronological_order() {
        let metrics = Arc::new(StubMetrics::empty());
        let september = Month::new(2023, 9).unwrap();
        let november = Month::new(2023, 11).unwrap();
        metrics
            .trends
            .lock()
            .unwrap()
            .push(CategoryMonthlyTotal::new(september, -1000, 1));
        metrics
            .trends
            .lock()
            .unwrap()
            .push(CategoryMonthlyTotal::new(november, -1550, 2));
        let service = service(metrics);
        let trends = service
            .category_trends("valid", &food_id().to_string(), Some(3), Some("2023-11"))
            .await
            .unwrap();
        let months: Vec<String> = trends.iter().map(|t| t.month().as_str()).collect();
        assert_eq!(months, vec!["2023-09", "2023-10", "2023-11"]);
        assert_eq!(trends[0].total_cents(), -1000);
        assert_eq!(trends[1].total_cents(), 0, "zero-filled gap month");
        assert_eq!(trends[1].transaction_count(), 0);
        assert_eq!(trends[2].total_cents(), -1550);
    }

    #[tokio::test]
    async fn category_trends_defaults_to_three_months_and_the_current_month() {
        let service = service(Arc::new(StubMetrics::empty()));
        let trends = service
            .category_trends("valid", &food_id().to_string(), None, None)
            .await
            .unwrap();
        let months: Vec<String> = trends.iter().map(|t| t.month().as_str()).collect();
        assert_eq!(months, vec!["2023-09", "2023-10", "2023-11"]);
    }

    #[tokio::test]
    async fn category_trends_rejects_unknown_categories_and_bad_months() {
        let service = service(Arc::new(StubMetrics::empty()));
        let ghost = CategoryId::new().to_string();
        assert_eq!(
            service.category_trends("valid", &ghost, None, None).await,
            Err(MetricsServiceError::NotFound)
        );
        assert!(matches!(
            service
                .category_trends("valid", "not-a-uuid", None, None)
                .await,
            Err(MetricsServiceError::Validation(_))
        ));
        for bad in [Some(0), Some(61)] {
            assert!(matches!(
                service
                    .category_trends("valid", &food_id().to_string(), bad, None)
                    .await,
                Err(MetricsServiceError::Validation(_))
            ));
        }
    }
}

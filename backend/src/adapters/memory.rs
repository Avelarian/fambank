//! In-memory adapters for the repository ports. Used by tests and handy for
//! local demos; not for production persistence.
//!
//! Besides the user repository, this module provides the transaction and
//! metrics repositories backed by one shared [`InMemoryStore`]. Like the
//! Postgres adapter, the in-memory transaction repository keeps the
//! pre-computed monthly summaries in sync atomically with every
//! transaction create/delete (spec 002, ticket T4), so the metrics
//! repository always reads consistent summary rows.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use crate::domain::category::{CategoryId, CategoryRepository};
use crate::domain::metrics::{
    CategoryMonthlyTotal, CategorySpending, MetricsRepository, MetricsRepositoryError, Month,
    MonthlyTotals,
};
use crate::domain::transaction::{Transaction, TransactionId};
use crate::domain::user::{Email, User, UserId};
use crate::ports::{RepositoryError, TransactionRepository, UserRepository};

/// [`UserRepository`] storing users in a `HashMap` behind a mutex.
#[derive(Default)]
pub struct InMemoryUserRepository {
    users: Mutex<HashMap<UserId, User>>,
}

impl InMemoryUserRepository {
    /// Creates an empty repository.
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl UserRepository for InMemoryUserRepository {
    async fn save(&self, user: &User) -> Result<(), RepositoryError> {
        let mut users = self.users.lock().expect("users mutex poisoned");
        if users.values().any(|u| u.email() == user.email()) {
            return Err(RepositoryError::DuplicateEmail);
        }
        users.insert(user.id(), user.clone());
        Ok(())
    }

    async fn find_by_id(&self, id: UserId) -> Result<Option<User>, RepositoryError> {
        let users = self.users.lock().expect("users mutex poisoned");
        Ok(users.get(&id).cloned())
    }

    async fn find_by_email(&self, email: &Email) -> Result<Option<User>, RepositoryError> {
        let users = self.users.lock().expect("users mutex poisoned");
        Ok(users.values().find(|u| u.email() == email).cloned())
    }
}

// ------------------------------------------------------- monthly summaries ----

/// One in-memory `monthly_summaries` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonthlySummaryRow {
    user_id: UserId,
    month: String,
    category_id: Option<CategoryId>,
    total_cents: i64,
    transaction_count: i64,
}

impl MonthlySummaryRow {
    /// The owning user.
    pub fn user_id(&self) -> UserId {
        self.user_id
    }

    /// The `YYYY-MM` key.
    pub fn month(&self) -> &str {
        &self.month
    }

    /// The category, `None` for the uncategorized row.
    pub fn category_id(&self) -> Option<CategoryId> {
        self.category_id
    }

    /// The signed total in cents.
    pub fn total_cents(&self) -> i64 {
        self.total_cents
    }

    /// How many transactions went into this row.
    pub fn transaction_count(&self) -> i64 {
        self.transaction_count
    }
}

/// Shared in-memory state: the transactions plus their pre-computed monthly
/// summaries. Clone the `Arc` to share the store between the transaction
/// repository (writer) and the metrics repository (reader).
#[derive(Default)]
pub struct InMemoryStore {
    transactions: Mutex<Vec<Transaction>>,
    summaries: Mutex<Vec<MonthlySummaryRow>>,
}

impl InMemoryStore {
    /// Creates a new shared store.
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// All summary rows (for assertions in tests).
    pub fn summary_rows(&self) -> Vec<MonthlySummaryRow> {
        self.summaries
            .lock()
            .expect("summaries mutex poisoned")
            .clone()
    }

    /// Adds (or subtracts, for a negative delta) the transaction's amount to
    /// its (user, month, category) summary row, mirroring the Postgres upsert.
    fn apply_delta(&self, transaction: &Transaction, sign: i64) {
        let month = Month::from_date(transaction.date()).as_str();
        let mut summaries = self.summaries.lock().expect("summaries mutex poisoned");
        let row = summaries.iter_mut().find(|row| {
            row.user_id == transaction.user_id()
                && row.month == month
                && row.category_id == transaction.category_id()
        });
        match row {
            Some(row) => {
                row.total_cents += sign * transaction.amount().to_cents();
                row.transaction_count += sign;
            }
            None => summaries.push(MonthlySummaryRow {
                user_id: transaction.user_id(),
                month,
                category_id: transaction.category_id(),
                total_cents: sign * transaction.amount().to_cents(),
                transaction_count: sign,
            }),
        }
        // Rows that reached zero transactions are dropped, exactly like the
        // Postgres adapter deletes them.
        summaries.retain(|row| row.transaction_count > 0);
    }
}

/// [`MetricsRepository`] test double that always returns empty results.
/// Handy for tests that wire the full router but never call the metrics
/// endpoints.
#[derive(Default)]
pub struct EmptyMetricsRepository;

impl EmptyMetricsRepository {
    /// Creates the empty stub.
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl MetricsRepository for EmptyMetricsRepository {
    async fn spending_by_category(
        &self,
        _user_id: UserId,
        _month: Month,
    ) -> Result<Vec<CategorySpending>, MetricsRepositoryError> {
        Ok(Vec::new())
    }

    async fn totals_for_month(
        &self,
        _user_id: UserId,
        month: Month,
    ) -> Result<MonthlyTotals, MetricsRepositoryError> {
        Ok(MonthlyTotals::new(month, 0, 0, 0))
    }

    async fn category_totals_for_months(
        &self,
        _user_id: UserId,
        _category_id: CategoryId,
        _months: &[Month],
    ) -> Result<Vec<CategoryMonthlyTotal>, MetricsRepositoryError> {
        Ok(Vec::new())
    }
}

/// [`TransactionRepository`] storing transactions in memory and keeping the
/// shared [`InMemoryStore`]'s monthly summaries in sync on every write.
pub struct InMemoryTransactionRepository {
    store: Arc<InMemoryStore>,
}

impl InMemoryTransactionRepository {
    /// Creates the repository sharing the given store.
    pub fn new(store: Arc<InMemoryStore>) -> Self {
        Self { store }
    }
}

#[async_trait]
impl TransactionRepository for InMemoryTransactionRepository {
    async fn save(&self, transaction: &Transaction) -> Result<(), RepositoryError> {
        let mut transactions = self.store.transactions.lock().expect("mutex poisoned");
        transactions.push(transaction.clone());
        drop(transactions);
        // Same "atomic" step as the Postgres adapter: the summary row is
        // updated together with the insert.
        self.store.apply_delta(transaction, 1);
        Ok(())
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<Transaction>, RepositoryError> {
        Ok(self
            .store
            .transactions
            .lock()
            .expect("mutex poisoned")
            .iter()
            .filter(|t| t.user_id() == user_id)
            .cloned()
            .collect())
    }

    async fn delete(
        &self,
        user_id: UserId,
        transaction_id: TransactionId,
    ) -> Result<(), RepositoryError> {
        let mut transactions = self.store.transactions.lock().expect("mutex poisoned");
        let Some(index) = transactions
            .iter()
            .position(|t| t.id() == transaction_id && t.user_id() == user_id)
        else {
            return Err(RepositoryError::NotFound);
        };
        let transaction = transactions.remove(index);
        drop(transactions);
        self.store.apply_delta(&transaction, -1);
        Ok(())
    }
}

/// [`MetricsRepository`] reading the monthly summaries from the shared
/// [`InMemoryStore`]. Category names/types are joined from the given
/// [`CategoryRepository`], like the Postgres adapter joins `categories`.
pub struct InMemoryMetricsRepository {
    store: Arc<InMemoryStore>,
    categories: Arc<dyn CategoryRepository>,
}

impl InMemoryMetricsRepository {
    /// Creates the repository reading from the given store.
    pub fn new(store: Arc<InMemoryStore>, categories: Arc<dyn CategoryRepository>) -> Self {
        Self { store, categories }
    }
}

#[async_trait]
impl MetricsRepository for InMemoryMetricsRepository {
    async fn spending_by_category(
        &self,
        user_id: UserId,
        month: Month,
    ) -> Result<Vec<CategorySpending>, MetricsRepositoryError> {
        let month = month.as_str();
        let rows = self.store.summary_rows();
        let mut spending = Vec::new();
        for row in rows
            .iter()
            .filter(|row| row.user_id == user_id && row.month == month && row.category_id.is_some())
        {
            let category_id = row.category_id.expect("checked above");
            let Some(category) = self
                .categories
                .find_by_id(category_id)
                .await
                .map_err(|e| MetricsRepositoryError::Storage(e.to_string()))?
            else {
                continue;
            };
            spending.push(CategorySpending::new(
                category_id,
                category.name().as_str().to_string(),
                category.category_type(),
                row.total_cents,
                row.transaction_count,
            ));
        }
        // Biggest spending (most negative total) first.
        spending.sort_by_key(|s| s.total_cents());
        Ok(spending)
    }

    async fn totals_for_month(
        &self,
        user_id: UserId,
        month: Month,
    ) -> Result<MonthlyTotals, MetricsRepositoryError> {
        let month = month.as_str();
        let rows = self.store.summary_rows();
        let income_cents: i64 = rows
            .iter()
            .filter(|row| row.user_id == user_id && row.month == month && row.total_cents > 0)
            .map(|row| row.total_cents)
            .sum();
        let expense_cents: i64 = -rows
            .iter()
            .filter(|row| row.user_id == user_id && row.month == month && row.total_cents < 0)
            .map(|row| row.total_cents)
            .sum::<i64>();
        let transaction_count: i64 = rows
            .iter()
            .filter(|row| row.user_id == user_id && row.month == month)
            .map(|row| row.transaction_count)
            .sum();
        Ok(MonthlyTotals::new(
            Month::parse(&month).map_err(|e| MetricsRepositoryError::Storage(e.to_string()))?,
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
        let mut totals = Vec::new();
        for row in self.store.summary_rows().iter().filter(|row| {
            row.user_id == user_id
                && row.category_id == Some(category_id)
                && keys.contains(&row.month)
        }) {
            let month = Month::parse(&row.month)
                .map_err(|e| MetricsRepositoryError::Storage(e.to_string()))?;
            totals.push(CategoryMonthlyTotal::new(
                month,
                row.total_cents,
                row.transaction_count,
            ));
        }
        Ok(totals)
    }
}

//! In-memory adapters for the repository ports. Used by tests and handy
//! for local demos; not for production persistence.
//!
//! [`InMemoryStore`] is the shared in-memory "database": transactions,
//! pre-computed monthly summaries and categories live in it, so
//! [`InMemoryTransactionRepository`] (which maintains the summaries on
//! save/delete exactly like the Postgres adapter does),
//! [`InMemoryMetricsRepository`] and [`InMemoryCategoryRepository`] can be
//! wired together behind one `Arc`.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;

use crate::domain::category::{
    Category, CategoryId, CategoryName, CategoryRepository, CategoryRepositoryError, CategoryType,
};
use crate::domain::metrics::{
    CategoryMonthlyTotal, CategoryTotal, MetricsError, MetricsRepository, Month, MonthlyTotals,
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

/// One row of the pre-computed monthly summaries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SummaryRow {
    total_cents: i64,
    transaction_count: i64,
}

/// Key of a monthly summary row: (user, month `YYYY-MM`, category).
type SummaryKey = (UserId, String, Option<CategoryId>);

/// The shared in-memory store: transactions, monthly summaries and
/// categories.
#[derive(Default)]
pub struct InMemoryStore {
    transactions: Mutex<HashMap<TransactionId, Transaction>>,
    summaries: Mutex<HashMap<SummaryKey, SummaryRow>>,
    categories: Mutex<HashMap<CategoryId, Category>>,
}

impl InMemoryStore {
    /// Creates an empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// The month key (`YYYY-MM`) of a transaction date.
    fn month_of(transaction: &Transaction) -> String {
        Month::from_date(transaction.date()).as_str()
    }

    /// Adds (or retracts, with `sign = -1`) a transaction's contribution to
    /// its monthly summary row, dropping rows whose count reaches zero.
    fn apply_to_summary(&self, transaction: &Transaction, sign: i64) {
        let key = (
            transaction.user_id(),
            Self::month_of(transaction),
            transaction.category_id(),
        );
        let mut summaries = self.summaries.lock().expect("summaries mutex poisoned");
        let empty = {
            let row = summaries.entry(key.clone()).or_default();
            row.total_cents += sign * transaction.amount().to_cents();
            row.transaction_count += sign;
            row.transaction_count <= 0
        };
        if empty {
            summaries.remove(&key);
        }
    }
}

/// [`TransactionRepository`] backed by an [`InMemoryStore`].
///
/// Like the Postgres adapter, `save` and `delete` keep the monthly summaries
/// in sync with the transactions.
pub struct InMemoryTransactionRepository {
    store: Arc<InMemoryStore>,
}

impl InMemoryTransactionRepository {
    /// Creates the repository over the given shared store.
    pub fn new(store: Arc<InMemoryStore>) -> Self {
        Self { store }
    }
}

#[async_trait]
impl TransactionRepository for InMemoryTransactionRepository {
    async fn save(&self, transaction: &Transaction) -> Result<(), RepositoryError> {
        let mut transactions = self
            .store
            .transactions
            .lock()
            .expect("transactions poisoned");
        transactions.insert(transaction.id(), transaction.clone());
        drop(transactions);
        self.store.apply_to_summary(transaction, 1);
        Ok(())
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<Transaction>, RepositoryError> {
        let transactions = self
            .store
            .transactions
            .lock()
            .expect("transactions poisoned");
        let mut list: Vec<Transaction> = transactions
            .values()
            .filter(|t| t.user_id() == user_id)
            .cloned()
            .collect();
        list.sort_by_key(|t| std::cmp::Reverse(t.date()));
        Ok(list)
    }

    async fn delete(
        &self,
        user_id: UserId,
        transaction_id: TransactionId,
    ) -> Result<(), RepositoryError> {
        let mut transactions = self
            .store
            .transactions
            .lock()
            .expect("transactions poisoned");
        let transaction = transactions
            .get(&transaction_id)
            .filter(|t| t.user_id() == user_id)
            .cloned()
            .ok_or(RepositoryError::NotFound)?;
        transactions.remove(&transaction_id);
        drop(transactions);
        self.store.apply_to_summary(&transaction, -1);
        Ok(())
    }
}

/// [`MetricsRepository`] backed by an [`InMemoryStore`]; reads only the
/// pre-computed summaries.
pub struct InMemoryMetricsRepository {
    store: Arc<InMemoryStore>,
}

impl InMemoryMetricsRepository {
    /// Creates the repository over the given shared store.
    pub fn new(store: Arc<InMemoryStore>) -> Self {
        Self { store }
    }
}

#[async_trait]
impl MetricsRepository for InMemoryMetricsRepository {
    async fn spending_by_category(
        &self,
        user_id: UserId,
        month: Month,
    ) -> Result<Vec<CategoryTotal>, MetricsError> {
        let summaries = self.store.summaries.lock().expect("summaries poisoned");
        let month = month.as_str();
        let mut totals: Vec<CategoryTotal> = summaries
            .iter()
            .filter(|((user, m, category_id), _)| {
                *user == user_id && m == &month && category_id.is_some()
            })
            .map(|((_, _, category_id), row)| {
                CategoryTotal::new(
                    category_id.expect("filtered to categorized rows"),
                    row.total_cents,
                    row.transaction_count,
                )
            })
            .collect();
        // Biggest spending first: expense totals are negative, so ascending.
        totals.sort_by_key(|t| t.total_cents());
        Ok(totals)
    }

    async fn totals_for_month(
        &self,
        user_id: UserId,
        month: Month,
    ) -> Result<MonthlyTotals, MetricsError> {
        let summaries = self.store.summaries.lock().expect("summaries poisoned");
        let month = month.as_str();
        let mut income_cents = 0i64;
        let mut expense_cents = 0i64;
        let mut transaction_count = 0i64;
        for ((user, m, _), row) in summaries.iter() {
            if *user == user_id && m == &month {
                if row.total_cents > 0 {
                    income_cents += row.total_cents;
                } else {
                    expense_cents += row.total_cents;
                }
                transaction_count += row.transaction_count;
            }
        }
        Ok(MonthlyTotals::new(
            income_cents,
            expense_cents,
            transaction_count,
        ))
    }

    async fn category_monthly_totals(
        &self,
        user_id: UserId,
        category_id: CategoryId,
        months: &[Month],
    ) -> Result<Vec<CategoryMonthlyTotal>, MetricsError> {
        let summaries = self.store.summaries.lock().expect("summaries poisoned");
        let months: Vec<String> = months.iter().map(|m| m.as_str()).collect();
        let mut points: Vec<CategoryMonthlyTotal> = summaries
            .iter()
            .filter(|((user, m, cat), _)| {
                *user == user_id && *cat == Some(category_id) && months.contains(m)
            })
            .map(|((_, m, _), row)| {
                CategoryMonthlyTotal::new(
                    Month::parse(m).expect("stored months are valid YYYY-MM"),
                    row.total_cents,
                    row.transaction_count,
                )
            })
            .collect();
        points.sort_by_key(|p| p.month());
        Ok(points)
    }
}

/// [`CategoryRepository`] backed by an [`InMemoryStore`], optionally seeded
/// with the 9 predefined categories of the migration. Enforces the
/// "referenced by transactions" delete block like the Postgres
/// `ON DELETE RESTRICT` foreign key.
pub struct InMemoryCategoryRepository {
    store: Arc<InMemoryStore>,
}

impl InMemoryCategoryRepository {
    /// Creates the repository over the given shared store, seeded with the
    /// 9 predefined categories (same fixed ids as the seed migration).
    pub fn seeded(store: Arc<InMemoryStore>) -> Self {
        let predefined = [
            (
                "00000000-0000-0000-0000-000000000001",
                "Food",
                CategoryType::Expense,
            ),
            (
                "00000000-0000-0000-0000-000000000002",
                "Transport",
                CategoryType::Expense,
            ),
            (
                "00000000-0000-0000-0000-000000000003",
                "Clothes",
                CategoryType::Expense,
            ),
            (
                "00000000-0000-0000-0000-000000000004",
                "Housing",
                CategoryType::Expense,
            ),
            (
                "00000000-0000-0000-0000-000000000005",
                "Leisure",
                CategoryType::Expense,
            ),
            (
                "00000000-0000-0000-0000-000000000006",
                "Health",
                CategoryType::Expense,
            ),
            (
                "00000000-0000-0000-0000-000000000007",
                "Education",
                CategoryType::Expense,
            ),
            (
                "00000000-0000-0000-0000-000000000008",
                "Other",
                CategoryType::Expense,
            ),
            (
                "00000000-0000-0000-0000-000000000009",
                "Salary",
                CategoryType::Income,
            ),
        ];
        let repo = Self { store };
        {
            let mut categories = repo.store.categories.lock().expect("categories poisoned");
            for (id, name, category_type) in predefined {
                let category = Category::reconstitute(
                    CategoryId::from_str(id).expect("fixed uuid"),
                    CategoryName::new(name).expect("valid name"),
                    category_type,
                    true,
                    0,
                );
                categories.insert(category.id(), category);
            }
        }
        repo
    }

    /// Creates an empty repository over the given shared store.
    pub fn new(store: Arc<InMemoryStore>) -> Self {
        Self { store }
    }
}

#[async_trait]
impl CategoryRepository for InMemoryCategoryRepository {
    async fn save(&self, category: &Category) -> Result<(), CategoryRepositoryError> {
        let mut categories = self.store.categories.lock().expect("categories poisoned");
        if categories.values().any(|c| c.name() == category.name()) {
            return Err(CategoryRepositoryError::DuplicateName);
        }
        categories.insert(category.id(), category.clone());
        Ok(())
    }

    async fn find_by_id(
        &self,
        id: CategoryId,
    ) -> Result<Option<Category>, CategoryRepositoryError> {
        Ok(self
            .store
            .categories
            .lock()
            .expect("categories poisoned")
            .get(&id)
            .cloned())
    }

    async fn find_by_name(
        &self,
        name: &CategoryName,
    ) -> Result<Option<Category>, CategoryRepositoryError> {
        Ok(self
            .store
            .categories
            .lock()
            .expect("categories poisoned")
            .values()
            .find(|c| c.name() == name)
            .cloned())
    }

    async fn list_all(&self) -> Result<Vec<Category>, CategoryRepositoryError> {
        let mut all: Vec<Category> = self
            .store
            .categories
            .lock()
            .expect("categories poisoned")
            .values()
            .cloned()
            .collect();
        // Same ordering as the Postgres repo: predefined first, then by name.
        all.sort_by(|a, b| {
            b.is_predefined()
                .cmp(&a.is_predefined())
                .then_with(|| a.name().as_str().cmp(b.name().as_str()))
        });
        Ok(all)
    }

    async fn update(&self, category: &Category) -> Result<(), CategoryRepositoryError> {
        let mut categories = self.store.categories.lock().expect("categories poisoned");
        if !categories.contains_key(&category.id()) {
            return Err(CategoryRepositoryError::NotFound);
        }
        if categories
            .values()
            .any(|c| c.id() != category.id() && c.name() == category.name())
        {
            return Err(CategoryRepositoryError::DuplicateName);
        }
        categories.insert(category.id(), category.clone());
        Ok(())
    }

    async fn delete(&self, id: CategoryId) -> Result<(), CategoryRepositoryError> {
        let mut categories = self.store.categories.lock().expect("categories poisoned");
        if !categories.contains_key(&id) {
            return Err(CategoryRepositoryError::NotFound);
        }
        // Mirror the `transactions.category_id ... ON DELETE RESTRICT` FK.
        let referenced = self
            .store
            .transactions
            .lock()
            .expect("transactions poisoned")
            .values()
            .any(|t| t.category_id() == Some(id));
        if referenced {
            return Err(CategoryRepositoryError::ReferencedByTransactions);
        }
        categories.remove(&id);
        Ok(())
    }
}

/// A [`MetricsRepository`] test double that always returns empty results.
/// Useful for tests that wire the HTTP router but never query metrics.
#[derive(Default)]
pub struct EmptyMetricsRepository;

impl EmptyMetricsRepository {
    /// Creates the empty repository.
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
    ) -> Result<Vec<CategoryTotal>, MetricsError> {
        Ok(Vec::new())
    }

    async fn totals_for_month(
        &self,
        _user_id: UserId,
        _month: Month,
    ) -> Result<MonthlyTotals, MetricsError> {
        Ok(MonthlyTotals::default())
    }

    async fn category_monthly_totals(
        &self,
        _user_id: UserId,
        _category_id: CategoryId,
        _months: &[Month],
    ) -> Result<Vec<CategoryMonthlyTotal>, MetricsError> {
        Ok(Vec::new())
    }
}

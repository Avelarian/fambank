//! The transaction application service: authenticated creation of
//! transactions.
//!
//! Orchestrates the [`TransactionRepository`], [`TokenIssuer`] and [`Clock`]
//! ports. The bearer token is verified first (any failure is a single
//! `Unauthorized` error so the endpoint does not leak *why* it failed), then
//! the payload is validated and the transaction is persisted with the sign
//! derived from its type (income = positive, expense = negative).

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use chrono::NaiveDate;

use crate::domain::category::{CategoryId, CategoryName, CategoryRepository};
use crate::domain::claims::Claims;
use crate::domain::transaction::{
    Money, Note, Transaction, TransactionId, TransactionType, TransactionView,
};
use crate::ports::{Clock, RepositoryError, TokenIssuer, TransactionRepository};

/// A request to create a transaction. The fields are still unvalidated wire
/// values; [`TransactionService::create`] validates them.
#[derive(Clone, Debug)]
pub struct CreateTransactionRequest {
    /// The amount in major units (e.g. `12.34`). Must be positive and have
    /// at most two decimal places; the sign is derived from the type.
    pub amount: f64,
    /// The id (UUID) of the category the transaction belongs to, or `None`
    /// for an uncategorized transaction. A malformed UUID is a validation
    /// error.
    pub category_id: Option<String>,
    /// A free-form note (may be empty).
    pub note: String,
    /// The transaction date in ISO format (`YYYY-MM-DD`).
    pub date: String,
    /// `income` or `expense`.
    pub transaction_type: String,
}

impl CreateTransactionRequest {
    /// Creates a creation request from raw wire values.
    pub fn new(
        amount: f64,
        category_id: Option<String>,
        note: String,
        date: String,
        transaction_type: String,
    ) -> Self {
        Self {
            amount,
            category_id,
            note,
            date,
            transaction_type,
        }
    }
}

/// Errors the transaction service can return. Inbound adapters map these onto
/// HTTP status codes (400 / 401 / 500).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransactionServiceError {
    /// The bearer token is missing, malformed, has a bad signature or is
    /// expired. A single variant so callers cannot distinguish the causes.
    Unauthorized,
    /// The request failed validation (bad amount, category_id, note, date or type).
    Validation(String),
    /// No transaction with the given id exists for the authenticated user.
    NotFound,
    /// An unexpected infrastructure failure.
    Storage(String),
}

impl fmt::Display for TransactionServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unauthorized => f.write_str("unauthorized"),
            Self::Validation(msg) => write!(f, "validation failed: {msg}"),
            Self::NotFound => f.write_str("transaction not found"),
            Self::Storage(msg) => write!(f, "internal error: {msg}"),
        }
    }
}

impl std::error::Error for TransactionServiceError {}

/// The transaction service. Depends only on ports, held behind `Arc<dyn ...>`.
pub struct TransactionService {
    transactions: Arc<dyn TransactionRepository>,
    categories: Arc<dyn CategoryRepository>,
    tokens: Arc<dyn TokenIssuer>,
    clock: Arc<dyn Clock>,
}

impl TransactionService {
    /// Creates the service.
    pub fn new(
        transactions: Arc<dyn TransactionRepository>,
        categories: Arc<dyn CategoryRepository>,
        tokens: Arc<dyn TokenIssuer>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            transactions,
            categories,
            tokens,
            clock,
        }
    }

    /// Verifies a bearer token and returns its claims.
    ///
    /// Any verification failure (malformed, bad signature, expired) maps to
    /// the single [`TransactionServiceError::Unauthorized`] variant.
    pub fn authenticate(&self, token: &str) -> Result<Claims, TransactionServiceError> {
        let now = self.clock.now();
        self.tokens
            .verify(token, now)
            .map_err(|_| TransactionServiceError::Unauthorized)
    }

    /// Creates a transaction owned by the bearer-token subject.
    ///
    /// Returns a [`TransactionView`] with the category name resolved from
    /// `category_id` (`None` when uncategorized). Returns
    /// [`TransactionServiceError::Unauthorized`] when the token is
    /// missing/invalid/expired and [`TransactionServiceError::Validation`] for
    /// malformed input.
    pub async fn create(
        &self,
        token: &str,
        request: CreateTransactionRequest,
    ) -> Result<TransactionView, TransactionServiceError> {
        let claims = self.authenticate(token)?;
        let user_id = claims.sub();

        let cents = amount_to_cents(request.amount).map_err(TransactionServiceError::Validation)?;
        let category_id = request
            .category_id
            .as_deref()
            .map(|raw| {
                CategoryId::from_str(raw)
                    .map_err(|_| format!("invalid category_id '{raw}': expected a UUID"))
            })
            .transpose()
            .map_err(TransactionServiceError::Validation)?;
        let note = Note::new(&request.note)
            .map_err(|e| TransactionServiceError::Validation(e.to_string()))?;
        let date = parse_date(&request.date).map_err(TransactionServiceError::Validation)?;
        let transaction_type = TransactionType::from_str(&request.transaction_type)
            .map_err(|e| TransactionServiceError::Validation(e.to_string()))?;

        // The payload carries the magnitude; the sign comes from the type.
        let signed_amount = match transaction_type {
            TransactionType::Income => Money::from_cents(cents),
            TransactionType::Expense => Money::from_cents(-cents),
        };

        let transaction = Transaction::create(
            user_id,
            signed_amount,
            category_id,
            note,
            date,
            transaction_type,
        )
        .map_err(|e| TransactionServiceError::Validation(e.to_string()))?;

        self.transactions
            .save(&transaction)
            .await
            .map_err(|e| match e {
                RepositoryError::Storage(msg) => TransactionServiceError::Storage(msg),
                other => TransactionServiceError::Storage(other.to_string()),
            })?;
        self.view_for(&transaction).await
    }

    /// Lists all transactions owned by the bearer-token subject, newest
    /// first, each as a [`TransactionView`] with the category name resolved
    /// from `category_id` (`None` when uncategorized).
    ///
    /// Returns [`TransactionServiceError::Unauthorized`] when the token is
    /// missing/invalid/expired. The result is sorted by date descending here
    /// (a stable sort, so the repository's tie-break for equal dates is
    /// kept) so the newest-first guarantee does not depend on the repository.
    pub async fn list(&self, token: &str) -> Result<Vec<TransactionView>, TransactionServiceError> {
        let claims = self.authenticate(token)?;
        let mut transactions = self
            .transactions
            .list_for_user(claims.sub())
            .await
            .map_err(|e| match e {
                RepositoryError::Storage(msg) => TransactionServiceError::Storage(msg),
                other => TransactionServiceError::Storage(other.to_string()),
            })?;
        transactions.sort_by_key(|t| std::cmp::Reverse(t.date()));

        // Resolve each distinct category id exactly once.
        let mut names: std::collections::HashMap<CategoryId, Option<CategoryName>> =
            std::collections::HashMap::new();
        for transaction in &transactions {
            if let Some(id) = transaction.category_id() {
                if let std::collections::hash_map::Entry::Vacant(entry) = names.entry(id) {
                    let name = self.category_name(id).await?;
                    entry.insert(name);
                }
            }
        }
        Ok(transactions
            .into_iter()
            .map(|transaction| {
                let category_name = transaction
                    .category_id()
                    .and_then(|id| names.get(&id).cloned().flatten());
                TransactionView::new(transaction, category_name)
            })
            .collect())
    }

    /// Builds the [`TransactionView`] for a single transaction, resolving the
    /// category name from `category_id`.
    async fn view_for(
        &self,
        transaction: &Transaction,
    ) -> Result<TransactionView, TransactionServiceError> {
        let category_name = match transaction.category_id() {
            Some(id) => self.category_name(id).await?,
            None => None,
        };
        Ok(TransactionView::new(transaction.clone(), category_name))
    }

    /// Resolves a category id to its name; `None` when the category does not
    /// exist (the DTO then reports an uncategorized transaction).
    async fn category_name(
        &self,
        id: CategoryId,
    ) -> Result<Option<CategoryName>, TransactionServiceError> {
        self.categories
            .find_by_id(id)
            .await
            .map(|category| category.map(|c| c.name().clone()))
            .map_err(|e| TransactionServiceError::Storage(e.to_string()))
    }

    /// Deletes the transaction `id` owned by the bearer-token subject.
    ///
    /// The pre-computed monthly summary is retracted atomically by the
    /// repository. Returns [`TransactionServiceError::NotFound`] when no
    /// such transaction exists for this user (other users' transactions are
    /// indistinguishable from unknown ids), [`TransactionServiceError::Unauthorized`]
    /// when the token is missing/invalid/expired and
    /// [`TransactionServiceError::Validation`] for a malformed id.
    pub async fn delete(&self, token: &str, id: &str) -> Result<(), TransactionServiceError> {
        let claims = self.authenticate(token)?;
        let transaction_id = TransactionId::from_str(id)
            .map_err(|e| TransactionServiceError::Validation(e.to_string()))?;
        self.transactions
            .delete(claims.sub(), transaction_id)
            .await
            .map_err(|e| match e {
                RepositoryError::NotFound => TransactionServiceError::NotFound,
                other => TransactionServiceError::Storage(other.to_string()),
            })
    }
}

/// Parses a date in strict ISO `YYYY-MM-DD` form (zero-padded).
fn parse_date(value: &str) -> Result<NaiveDate, String> {
    // `NaiveDate::parse_from_str` alone accepts non-padded input like
    // `2025-3-1`, so the shape is checked explicitly first.
    let well_formed = value.len() == 10
        && value.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        });
    if !well_formed {
        return Err(format!("invalid date '{value}': expected YYYY-MM-DD"));
    }
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map_err(|_| format!("invalid date '{value}': expected YYYY-MM-DD"))
}

/// Converts a wire amount (major units, e.g. `12.34`) into integer cents.
///
/// The amount must be finite, positive, have at most two decimal places and
/// fit into an `i64` number of cents.
fn amount_to_cents(amount: f64) -> Result<i64, String> {
    if !amount.is_finite() {
        return Err("amount must be a finite number".to_string());
    }
    let cents = amount * 100.0;
    if cents > i64::MAX as f64 {
        return Err("amount is too large".to_string());
    }
    let rounded = cents.round();
    if (cents - rounded).abs() > 1e-6 {
        return Err("amount must have at most 2 decimal places".to_string());
    }
    let cents = rounded as i64;
    if cents <= 0 {
        return Err("amount must be greater than zero".to_string());
    }
    Ok(cents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_date_accepts_strict_iso_dates() {
        assert_eq!(
            parse_date("2025-03-01").unwrap(),
            NaiveDate::from_ymd_opt(2025, 3, 1).unwrap()
        );
    }

    #[test]
    fn parse_date_rejects_malformed_dates() {
        for bad in [
            "not-a-date",
            "2025-13-40",
            "2025-02-30",
            "01/03/2025",
            "2025-3-1",
            "2025-03-011",
            "",
        ] {
            assert!(parse_date(bad).is_err(), "{bad} must be rejected");
        }
    }

    #[test]
    fn amount_to_cents_accepts_whole_and_decimal_amounts() {
        assert_eq!(amount_to_cents(12.0), Ok(1200));
        assert_eq!(amount_to_cents(12.34), Ok(1234));
        assert_eq!(amount_to_cents(0.01), Ok(1));
        assert_eq!(amount_to_cents(5.0), Ok(500));
    }

    #[test]
    fn amount_to_cents_rejects_zero_negative_and_sub_cent_amounts() {
        assert!(amount_to_cents(0.0).is_err());
        assert!(amount_to_cents(-12.34).is_err());
        assert!(amount_to_cents(0.001).is_err());
        assert!(amount_to_cents(1.005).is_err());
    }

    #[test]
    fn amount_to_cents_rejects_non_finite_and_huge_amounts() {
        assert!(amount_to_cents(f64::NAN).is_err());
        assert!(amount_to_cents(f64::INFINITY).is_err());
        assert!(amount_to_cents(1e30).is_err());
    }
}

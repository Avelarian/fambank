//! Transaction domain types.

use std::fmt;
use std::str::FromStr;

use chrono::NaiveDate;
use uuid::Uuid;

use crate::domain::category::{CategoryId, CategoryName};
use crate::domain::user::UserId;

/// Unique identifier of a transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TransactionId(Uuid);

impl TransactionId {
    /// Generates a new random transaction id.
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    /// Returns the underlying UUID.
    pub fn as_uuid(self) -> Uuid {
        self.0
    }
}

impl Default for TransactionId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for TransactionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.to_string())
    }
}

impl FromStr for TransactionId {
    type Err = TransactionIdParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(s)
            .map(Self)
            .map_err(|_| TransactionIdParseError)
    }
}

/// Error returned when parsing a [`TransactionId`] from a string fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransactionIdParseError;

impl fmt::Display for TransactionIdParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid transaction id: expected a UUID")
    }
}

impl std::error::Error for TransactionIdParseError {}

/// Whether a transaction is income or an expense.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TransactionType {
    /// Money coming in.
    Income,
    /// Money going out.
    Expense,
}

impl TransactionType {
    /// Returns the wire representation (`income` / `expense`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Income => "income",
            Self::Expense => "expense",
        }
    }
}

impl fmt::Display for TransactionType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TransactionType {
    type Err = TransactionTypeParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "income" => Ok(Self::Income),
            "expense" => Ok(Self::Expense),
            _ => Err(TransactionTypeParseError),
        }
    }
}

/// Error returned when parsing a [`TransactionType`] from a string fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransactionTypeParseError;

impl fmt::Display for TransactionTypeParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid transaction type: expected 'income' or 'expense'")
    }
}

impl std::error::Error for TransactionTypeParseError {}

/// A monetary amount stored as integer cents to avoid floating-point errors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Money {
    cents: i64,
}

impl Money {
    /// Zero amount.
    pub const ZERO: Self = Self { cents: 0 };

    /// Creates an amount from integer cents.
    pub const fn from_cents(cents: i64) -> Self {
        Self { cents }
    }

    /// Returns the amount in integer cents.
    pub const fn to_cents(self) -> i64 {
        self.cents
    }

    /// Whether the amount is exactly zero.
    pub const fn is_zero(self) -> bool {
        self.cents == 0
    }
}

impl fmt::Display for Money {
    /// Formats as decimal units, e.g. `12.34` or `-0.05`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.cents < 0 { "-" } else { "" };
        let abs = self.cents.unsigned_abs();
        write!(f, "{sign}{}.{:02}", abs / 100, abs % 100)
    }
}

/// Maximum accepted length of a note.
pub const NOTE_MAX_LEN: usize = 500;

/// A free-form note attached to a transaction (may be empty).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Note(String);

impl Note {
    /// Validates a note: at most [`NOTE_MAX_LEN`] chars, may be empty.
    pub fn new(value: impl Into<String>) -> Result<Self, NoteError> {
        let value = value.into();
        if value.len() > NOTE_MAX_LEN {
            return Err(NoteError::TooLong);
        }
        Ok(Self(value))
    }

    /// Returns the note as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether the note is empty.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Errors that can occur while validating a [`Note`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteError {
    /// The note exceeds [`NOTE_MAX_LEN`] chars.
    TooLong,
}

impl fmt::Display for NoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong => write!(f, "note must not exceed {NOTE_MAX_LEN} characters"),
        }
    }
}

impl std::error::Error for NoteError {}

/// Errors that can occur while creating a [`Transaction`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransactionError {
    /// The amount must be non-zero.
    ZeroAmount,
}

impl fmt::Display for TransactionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroAmount => f.write_str("transaction amount must be non-zero"),
        }
    }
}

impl std::error::Error for TransactionError {}

/// A transaction aggregate: money in or out, owned by a user.
///
/// The transaction references a [`Category`](crate::domain::category::Category)
/// via `category_id` (foreign key), or is uncategorized (`None`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transaction {
    id: TransactionId,
    user_id: UserId,
    amount: Money,
    category_id: Option<CategoryId>,
    note: Note,
    date: NaiveDate,
    transaction_type: TransactionType,
}

impl Transaction {
    /// Creates a new transaction with a freshly generated id.
    ///
    /// The amount must be non-zero; income is a positive amount and
    /// expense a negative one. `category_id` is optional: `None` means
    /// uncategorized.
    #[allow(clippy::too_many_arguments)]
    pub fn create(
        user_id: UserId,
        amount: Money,
        category_id: Option<CategoryId>,
        note: Note,
        date: NaiveDate,
        transaction_type: TransactionType,
    ) -> Result<Self, TransactionError> {
        if amount.is_zero() {
            return Err(TransactionError::ZeroAmount);
        }
        Ok(Self::reconstitute(
            TransactionId::new(),
            user_id,
            amount,
            category_id,
            note,
            date,
            transaction_type,
        ))
    }

    /// Rebuilds a transaction from persisted fields, keeping the stored id.
    ///
    /// Used by repository adapters when hydrating rows; unlike [`create`](Self::create)
    /// it does not validate (the stored data was validated on the way in).
    #[allow(clippy::too_many_arguments)]
    pub fn reconstitute(
        id: TransactionId,
        user_id: UserId,
        amount: Money,
        category_id: Option<CategoryId>,
        note: Note,
        date: NaiveDate,
        transaction_type: TransactionType,
    ) -> Self {
        Self {
            id,
            user_id,
            amount,
            category_id,
            note,
            date,
            transaction_type,
        }
    }

    /// The transaction's unique id.
    pub fn id(&self) -> TransactionId {
        self.id
    }

    /// The id of the user who owns this transaction.
    pub fn user_id(&self) -> UserId {
        self.user_id
    }

    /// The signed amount (positive = income, negative = expense).
    pub fn amount(&self) -> Money {
        self.amount
    }

    /// The id of the category this transaction belongs to, if any.
    pub fn category_id(&self) -> Option<CategoryId> {
        self.category_id
    }

    /// The note.
    pub fn note(&self) -> &Note {
        &self.note
    }

    /// The date the transaction occurred on.
    pub fn date(&self) -> NaiveDate {
        self.date
    }

    /// Whether this is income or an expense.
    pub fn transaction_type(&self) -> TransactionType {
        self.transaction_type
    }
}

/// A [`Transaction`] read model enriched with the *name* of its category,
/// resolved from `category_id` through the category repository (spec 003,
/// ticket T1). `category_name` is `None` when the transaction is
/// uncategorized (or the category no longer exists).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransactionWithCategory {
    transaction: Transaction,
    category_name: Option<CategoryName>,
}

impl TransactionWithCategory {
    /// Combines a transaction with its resolved category name.
    pub fn new(transaction: Transaction, category_name: Option<CategoryName>) -> Self {
        Self {
            transaction,
            category_name,
        }
    }

    /// The underlying transaction.
    pub fn transaction(&self) -> &Transaction {
        &self.transaction
    }

    /// The name of the transaction's category, or `None` when uncategorized.
    pub fn category_name(&self) -> Option<&CategoryName> {
        self.category_name.as_ref()
    }

    /// Consumes the read model and returns the underlying transaction.
    pub fn into_transaction(self) -> Transaction {
        self.transaction
    }
}

//! Transaction domain types.

use std::error::Error;
use std::fmt;
use std::str::FromStr;

use chrono::NaiveDate;
use uuid::Uuid;

use super::user::UserId;

/// Maximum length of a [`Category`], in characters.
pub const MAX_CATEGORY_LEN: usize = 64;

/// Maximum length of a [`Note`], in characters.
pub const MAX_NOTE_LEN: usize = 500;

/// Unique identifier of a transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TransactionId(Uuid);

impl TransactionId {
    /// Generates a new random transaction id.
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    /// Wraps an existing UUID.
    pub fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }

    /// Returns the underlying UUID.
    pub fn as_uuid(&self) -> &Uuid {
        &self.0
    }
}

impl Default for TransactionId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for TransactionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for TransactionId {
    type Err = uuid::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(s).map(Self)
    }
}

/// Whether a transaction is income or an expense.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransactionType {
    /// Money coming in.
    Income,
    /// Money going out.
    Expense,
}

impl TransactionType {
    /// Returns the lowercase wire representation.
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

/// Error returned when parsing an unknown [`TransactionType`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionTypeParseError;

impl fmt::Display for TransactionTypeParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("transaction type must be 'income' or 'expense'")
    }
}

impl Error for TransactionTypeParseError {}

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

/// An amount of money stored as integer cents to avoid floating-point errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Money {
    cents: i64,
}

impl Money {
    /// Creates an amount from integer cents.
    pub const fn from_cents(cents: i64) -> Self {
        Self { cents }
    }

    /// The zero amount.
    pub const fn zero() -> Self {
        Self { cents: 0 }
    }

    /// Returns the amount in integer cents.
    pub const fn cents(self) -> i64 {
        self.cents
    }

    /// Whether the amount is exactly zero.
    pub const fn is_zero(self) -> bool {
        self.cents == 0
    }
}

impl fmt::Display for Money {
    /// Formats the amount as an exact decimal, e.g. `-0.05` or `123.45`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.cents < 0 { "-" } else { "" };
        let abs = self.cents.unsigned_abs();
        write!(f, "{sign}{}.{:02}", abs / 100, abs % 100)
    }
}

/// A transaction category, e.g. "Groceries".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category(String);

/// Errors returned when parsing a [`Category`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CategoryError {
    /// The category was empty or only whitespace.
    Empty,
    /// The category exceeded [`MAX_CATEGORY_LEN`] characters.
    TooLong {
        /// The maximum allowed length.
        max: usize,
    },
}

impl fmt::Display for CategoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("category must not be empty"),
            Self::TooLong { max } => write!(f, "category must be at most {max} characters"),
        }
    }
}

impl Error for CategoryError {}

impl Category {
    /// Parses a category, trimming whitespace and enforcing the length bound.
    pub fn new(input: impl Into<String>) -> Result<Self, CategoryError> {
        let trimmed = input.into().trim().to_owned();
        if trimmed.is_empty() {
            return Err(CategoryError::Empty);
        }
        if trimmed.chars().count() > MAX_CATEGORY_LEN {
            return Err(CategoryError::TooLong {
                max: MAX_CATEGORY_LEN,
            });
        }
        Ok(Self(trimmed))
    }

    /// Returns the category as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Category {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A free-form note attached to a transaction. May be empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note(String);

/// Errors returned when parsing a [`Note`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteError {
    /// The note exceeded [`MAX_NOTE_LEN`] characters.
    TooLong {
        /// The maximum allowed length.
        max: usize,
    },
}

impl fmt::Display for NoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong { max } => write!(f, "note must be at most {max} characters"),
        }
    }
}

impl Error for NoteError {}

impl Note {
    /// Parses a note, enforcing the length bound. Empty notes are allowed.
    pub fn new(input: impl Into<String>) -> Result<Self, NoteError> {
        let note = input.into();
        if note.chars().count() > MAX_NOTE_LEN {
            return Err(NoteError::TooLong { max: MAX_NOTE_LEN });
        }
        Ok(Self(note))
    }

    /// Returns the note as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Errors returned when creating a [`Transaction`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransactionError {
    /// A transaction amount must be non-zero.
    ZeroAmount,
}

impl fmt::Display for TransactionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroAmount => f.write_str("transaction amount must be non-zero"),
        }
    }
}

impl Error for TransactionError {}

/// An income/expense transaction owned by a user.
#[derive(Debug, Clone)]
pub struct Transaction {
    id: TransactionId,
    user_id: UserId,
    amount: Money,
    category: Category,
    note: Option<Note>,
    date: NaiveDate,
    transaction_type: TransactionType,
}

impl Transaction {
    /// Creates a new transaction, rejecting zero amounts.
    pub fn create(
        user_id: UserId,
        amount: Money,
        category: Category,
        note: Option<Note>,
        date: NaiveDate,
        transaction_type: TransactionType,
    ) -> Result<Self, TransactionError> {
        if amount.is_zero() {
            return Err(TransactionError::ZeroAmount);
        }
        Ok(Self {
            id: TransactionId::new(),
            user_id,
            amount,
            category,
            note,
            date,
            transaction_type,
        })
    }

    /// The transaction's unique id.
    pub fn id(&self) -> &TransactionId {
        &self.id
    }

    /// The id of the user who owns this transaction.
    pub fn user_id(&self) -> &UserId {
        &self.user_id
    }

    /// The signed amount (positive for income, negative for expense).
    pub fn amount(&self) -> Money {
        self.amount
    }

    /// The transaction category.
    pub fn category(&self) -> &Category {
        &self.category
    }

    /// The optional note.
    pub fn note(&self) -> Option<&Note> {
        self.note.as_ref()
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

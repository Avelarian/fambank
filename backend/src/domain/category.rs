//! Category domain types: the [`Category`] entity (predefined + user-defined
//! custom categories), its id, name and type, plus the [`CategoryRepository`]
//! outbound port.
//!
//! Note: this module is the home of the *category entity*. Transactions
//! reference a category via a `category_id` foreign key (spec 002, ticket
//! T2), so renaming a category automatically applies to all transactions
//! referencing it.

use std::fmt;
use std::str::FromStr;

use async_trait::async_trait;
use uuid::Uuid;

/// Maximum accepted length of a category name.
pub const CATEGORY_NAME_MAX_LEN: usize = 64;

/// Unique identifier of a category.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CategoryId(Uuid);

impl CategoryId {
    /// Generates a new random category id.
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    /// Returns the underlying UUID.
    pub fn as_uuid(self) -> Uuid {
        self.0
    }
}

impl Default for CategoryId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for CategoryId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.to_string())
    }
}

impl FromStr for CategoryId {
    type Err = CategoryIdParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(s)
            .map(Self)
            .map_err(|_| CategoryIdParseError)
    }
}

/// Error returned when parsing a [`CategoryId`] from a string fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategoryIdParseError;

impl fmt::Display for CategoryIdParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid category id: expected a UUID")
    }
}

impl std::error::Error for CategoryIdParseError {}

/// A validated category name (non-empty, at most [`CATEGORY_NAME_MAX_LEN`]
/// chars).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CategoryName(String);

impl CategoryName {
    /// Validates a category name.
    pub fn new(value: impl Into<String>) -> Result<Self, CategoryNameError> {
        let value = value.into();
        if value.is_empty() {
            return Err(CategoryNameError::Empty);
        }
        if value.len() > CATEGORY_NAME_MAX_LEN {
            return Err(CategoryNameError::TooLong);
        }
        Ok(Self(value))
    }

    /// Returns the name as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CategoryName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for CategoryName {
    type Err = CategoryNameError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

/// Errors that can occur while validating a [`CategoryName`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CategoryNameError {
    /// The name is empty.
    Empty,
    /// The name exceeds [`CATEGORY_NAME_MAX_LEN`] chars.
    TooLong,
}

impl fmt::Display for CategoryNameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("category name must not be empty"),
            Self::TooLong => {
                write!(
                    f,
                    "category name must not exceed {CATEGORY_NAME_MAX_LEN} characters"
                )
            }
        }
    }
}

impl std::error::Error for CategoryNameError {}

/// Whether a category groups income or expense transactions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CategoryType {
    /// Money coming in.
    Income,
    /// Money going out.
    Expense,
}

impl CategoryType {
    /// Returns the wire representation (`income` / `expense`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Income => "income",
            Self::Expense => "expense",
        }
    }
}

impl fmt::Display for CategoryType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for CategoryType {
    type Err = CategoryTypeParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "income" => Ok(Self::Income),
            "expense" => Ok(Self::Expense),
            _ => Err(CategoryTypeParseError),
        }
    }
}

/// Error returned when parsing a [`CategoryType`] from a string fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategoryTypeParseError;

impl fmt::Display for CategoryTypeParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid category type: expected 'income' or 'expense'")
    }
}

impl std::error::Error for CategoryTypeParseError {}

/// A category: a named label of a given [`CategoryType`], either predefined
/// (seeded by a migration) or user-defined.
///
/// Transactions reference a category via its id (foreign key), so renaming
/// a category automatically applies to every transaction referencing it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Category {
    id: CategoryId,
    name: CategoryName,
    category_type: CategoryType,
    is_predefined: bool,
    created_at: u64,
}

impl Category {
    /// Creates a new custom (non-predefined) category with a freshly
    /// generated id.
    pub fn create(name: CategoryName, category_type: CategoryType, created_at: u64) -> Self {
        Self::reconstitute(CategoryId::new(), name, category_type, false, created_at)
    }

    /// Rebuilds a category from persisted fields, keeping the stored id and
    /// predefined flag.
    ///
    /// Used by repository adapters when hydrating rows; unlike [`create`](Self::create)
    /// it does not validate (the stored data was validated on the way in).
    pub fn reconstitute(
        id: CategoryId,
        name: CategoryName,
        category_type: CategoryType,
        is_predefined: bool,
        created_at: u64,
    ) -> Self {
        Self {
            id,
            name,
            category_type,
            is_predefined,
            created_at,
        }
    }

    /// Renames the category. Because transactions reference the category by
    /// id, the new name automatically applies to all of them.
    pub fn rename(&mut self, name: CategoryName) {
        self.name = name;
    }

    /// The category's unique id.
    pub fn id(&self) -> CategoryId {
        self.id
    }

    /// The category's name.
    pub fn name(&self) -> &CategoryName {
        &self.name
    }

    /// Whether the category is for income or expenses.
    pub fn category_type(&self) -> CategoryType {
        self.category_type
    }

    /// Whether the category was seeded by a migration (vs. user-defined).
    pub fn is_predefined(&self) -> bool {
        self.is_predefined
    }

    /// Unix timestamp (seconds) of when the category was created.
    pub fn created_at(&self) -> u64 {
        self.created_at
    }
}

/// Errors a category repository can return.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CategoryRepositoryError {
    /// No row matched the query.
    NotFound,
    /// A category with the same name already exists.
    DuplicateName,
    /// The category is still referenced by transactions (the
    /// `transactions.category_id` foreign key is `ON DELETE RESTRICT`), so it
    /// cannot be deleted.
    ReferencedByTransactions,
    /// Any other storage failure.
    Storage(String),
}

impl fmt::Display for CategoryRepositoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("category not found"),
            Self::DuplicateName => f.write_str("a category with this name already exists"),
            Self::ReferencedByTransactions => {
                f.write_str("category is referenced by transactions and cannot be deleted")
            }
            Self::Storage(msg) => write!(f, "storage error: {msg}"),
        }
    }
}

impl std::error::Error for CategoryRepositoryError {}

/// Persistence port for categories.
///
/// Full CRUD: create, find by id / by name, list all, update (rename) and
/// delete. Deleting a category that transactions reference is blocked by the
/// `transactions.category_id` foreign key (spec 002, ticket T2).
#[async_trait]
pub trait CategoryRepository: Send + Sync {
    /// Persists a new category. Returns
    /// [`CategoryRepositoryError::DuplicateName`] when the name is taken.
    async fn save(&self, category: &Category) -> Result<(), CategoryRepositoryError>;

    /// Looks a category up by id.
    async fn find_by_id(&self, id: CategoryId)
        -> Result<Option<Category>, CategoryRepositoryError>;

    /// Looks a category up by name.
    async fn find_by_name(
        &self,
        name: &CategoryName,
    ) -> Result<Option<Category>, CategoryRepositoryError>;

    /// Lists all categories (predefined first, then custom), ordered by name
    /// within each group.
    async fn list_all(&self) -> Result<Vec<Category>, CategoryRepositoryError>;

    /// Persists changes to an existing category (e.g. a rename). Returns
    /// [`CategoryRepositoryError::NotFound`] when the id is unknown.
    async fn update(&self, category: &Category) -> Result<(), CategoryRepositoryError>;

    /// Deletes a category by id. Returns [`CategoryRepositoryError::NotFound`]
    /// when the id is unknown and
    /// [`CategoryRepositoryError::ReferencedByTransactions`] when transactions
    /// still reference it (enforced by the `ON DELETE RESTRICT` foreign key).
    async fn delete(&self, id: CategoryId) -> Result<(), CategoryRepositoryError>;
}

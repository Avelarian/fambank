//! The category application service: authenticated category management
//! (spec 002, ticket T3).
//!
//! Orchestrates the [`CategoryRepository`], [`TokenIssuer`] and [`Clock`]
//! ports. The bearer token is verified first (any failure is a single
//! `Unauthorized` error so the endpoint does not leak *why* it failed), then
//! the use case runs:
//!
//! - `list` — all categories (predefined + custom),
//! - `create` — a new custom category (duplicate names are a conflict),
//! - `rename` — renames a category; transactions reference categories by id
//!   (foreign key), so they automatically "show" the new name,
//! - `delete` — deletes a category, blocked while transactions reference it.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use crate::domain::category::{
    Category, CategoryId, CategoryName, CategoryRepository, CategoryRepositoryError, CategoryType,
};
use crate::domain::claims::Claims;
use crate::ports::{Clock, TokenIssuer};

/// A request to create a custom category. The fields are still unvalidated
/// wire values; [`CategoryService::create`] validates them.
#[derive(Clone, Debug)]
pub struct CreateCategoryRequest {
    /// The category name (non-empty, at most 64 chars).
    pub name: String,
    /// `income` or `expense`.
    pub category_type: String,
}

impl CreateCategoryRequest {
    /// Creates a creation request from raw wire values.
    pub fn new(name: String, category_type: String) -> Self {
        Self {
            name,
            category_type,
        }
    }
}

/// A request to rename a category.
#[derive(Clone, Debug)]
pub struct RenameCategoryRequest {
    /// The new name.
    pub name: String,
}

impl RenameCategoryRequest {
    /// Creates a rename request from a raw wire value.
    pub fn new(name: String) -> Self {
        Self { name }
    }
}

/// Errors the category service can return. Inbound adapters map these onto
/// HTTP status codes (400 / 401 / 404 / 409 / 500).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CategoryServiceError {
    /// The bearer token is missing, malformed, has a bad signature or is
    /// expired. A single variant so callers cannot distinguish the causes.
    Unauthorized,
    /// The request failed validation (bad id, name or type).
    Validation(String),
    /// No category with the given id exists.
    NotFound,
    /// A category with the given name already exists.
    DuplicateName,
    /// The category is still referenced by transactions and cannot be deleted.
    ReferencedByTransactions,
    /// An unexpected infrastructure failure.
    Storage(String),
}

impl fmt::Display for CategoryServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unauthorized => f.write_str("unauthorized"),
            Self::Validation(msg) => write!(f, "validation failed: {msg}"),
            Self::NotFound => f.write_str("category not found"),
            Self::DuplicateName => f.write_str("a category with this name already exists"),
            Self::ReferencedByTransactions => {
                f.write_str("category is referenced by transactions and cannot be deleted")
            }
            Self::Storage(msg) => write!(f, "internal error: {msg}"),
        }
    }
}

impl std::error::Error for CategoryServiceError {}

/// Maps a [`CategoryRepositoryError`] onto a [`CategoryServiceError`].
fn map_repo_error(err: CategoryRepositoryError) -> CategoryServiceError {
    match err {
        CategoryRepositoryError::NotFound => CategoryServiceError::NotFound,
        CategoryRepositoryError::DuplicateName => CategoryServiceError::DuplicateName,
        CategoryRepositoryError::ReferencedByTransactions => {
            CategoryServiceError::ReferencedByTransactions
        }
        CategoryRepositoryError::Storage(msg) => CategoryServiceError::Storage(msg),
    }
}

/// The category service. Depends only on ports, held behind `Arc<dyn ...>`.
pub struct CategoryService {
    categories: Arc<dyn CategoryRepository>,
    tokens: Arc<dyn TokenIssuer>,
    clock: Arc<dyn Clock>,
}

impl CategoryService {
    /// Creates the service.
    pub fn new(
        categories: Arc<dyn CategoryRepository>,
        tokens: Arc<dyn TokenIssuer>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            categories,
            tokens,
            clock,
        }
    }

    /// Verifies a bearer token and returns its claims.
    ///
    /// Any verification failure (malformed, bad signature, expired) maps to
    /// the single [`CategoryServiceError::Unauthorized`] variant.
    pub fn authenticate(&self, token: &str) -> Result<Claims, CategoryServiceError> {
        let now = self.clock.now();
        self.tokens
            .verify(token, now)
            .map_err(|_| CategoryServiceError::Unauthorized)
    }

    /// Lists all categories (predefined first, then custom), for the
    /// authenticated caller.
    pub async fn list(&self, token: &str) -> Result<Vec<Category>, CategoryServiceError> {
        self.authenticate(token)?;
        self.categories.list_all().await.map_err(map_repo_error)
    }

    /// Creates a custom category for the authenticated caller.
    ///
    /// Returns [`CategoryServiceError::DuplicateName`] when the name is
    /// already taken (by a predefined or custom category) and
    /// [`CategoryServiceError::Validation`] for a malformed name or type.
    pub async fn create(
        &self,
        token: &str,
        request: CreateCategoryRequest,
    ) -> Result<Category, CategoryServiceError> {
        self.authenticate(token)?;

        let name = CategoryName::new(&request.name)
            .map_err(|e| CategoryServiceError::Validation(e.to_string()))?;
        let category_type = CategoryType::from_str(&request.category_type)
            .map_err(|e| CategoryServiceError::Validation(e.to_string()))?;

        if self
            .categories
            .find_by_name(&name)
            .await
            .map_err(map_repo_error)?
            .is_some()
        {
            return Err(CategoryServiceError::DuplicateName);
        }

        let category = Category::create(name, category_type, self.clock.now());
        self.categories
            .save(&category)
            .await
            .map_err(map_repo_error)?;
        Ok(category)
    }

    /// Renames the category `id` for the authenticated caller.
    ///
    /// Transactions reference the category by id (foreign key), so the new
    /// name automatically applies to all of them. Returns
    /// [`CategoryServiceError::NotFound`] for an unknown id,
    /// [`CategoryServiceError::DuplicateName`] when the new name is taken by
    /// another category and [`CategoryServiceError::Validation`] for a
    /// malformed id or name.
    pub async fn rename(
        &self,
        token: &str,
        id: &str,
        request: RenameCategoryRequest,
    ) -> Result<Category, CategoryServiceError> {
        self.authenticate(token)?;

        let id = CategoryId::from_str(id)
            .map_err(|e| CategoryServiceError::Validation(e.to_string()))?;
        let mut category = self
            .categories
            .find_by_id(id)
            .await
            .map_err(map_repo_error)?
            .ok_or(CategoryServiceError::NotFound)?;

        let name = CategoryName::new(&request.name)
            .map_err(|e| CategoryServiceError::Validation(e.to_string()))?;
        if let Some(existing) = self
            .categories
            .find_by_name(&name)
            .await
            .map_err(map_repo_error)?
        {
            if existing.id() != id {
                return Err(CategoryServiceError::DuplicateName);
            }
        }

        category.rename(name);
        self.categories
            .update(&category)
            .await
            .map_err(map_repo_error)?;
        Ok(category)
    }

    /// Deletes the category `id` for the authenticated caller.
    ///
    /// Returns [`CategoryServiceError::NotFound`] for an unknown id,
    /// [`CategoryServiceError::ReferencedByTransactions`] when transactions
    /// still reference the category (blocked by the foreign key) and
    /// [`CategoryServiceError::Validation`] for a malformed id.
    pub async fn delete(&self, token: &str, id: &str) -> Result<(), CategoryServiceError> {
        self.authenticate(token)?;

        let id = CategoryId::from_str(id)
            .map_err(|e| CategoryServiceError::Validation(e.to_string()))?;
        self.categories.delete(id).await.map_err(map_repo_error)
    }
}

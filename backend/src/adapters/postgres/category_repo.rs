//! Postgres implementation of [`CategoryRepository`].

use std::str::FromStr;

use async_trait::async_trait;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::domain::category::{
    Category, CategoryId, CategoryName, CategoryRepository, CategoryRepositoryError, CategoryType,
};

/// `categories` table: uniqueness constraint on `name`.
const NAME_CONSTRAINT: &str = "categories_name_key";

/// [`CategoryRepository`] backed by a Postgres connection pool.
pub struct PgCategoryRepository {
    pool: PgPool,
}

impl PgCategoryRepository {
    /// Creates the repository from a Postgres connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn decode<T, E>(result: Result<T, E>) -> Result<T, sqlx::Error>
where
    E: std::error::Error + Send + Sync + 'static,
{
    result.map_err(|e| sqlx::Error::Decode(Box::new(e)))
}

/// Maps a [`sqlx::Error`] onto a [`CategoryRepositoryError`].
fn map_sqlx_error(err: sqlx::Error) -> CategoryRepositoryError {
    match &err {
        // `DELETE` of a category still referenced by `transactions.category_id`
        // violates the `ON DELETE RESTRICT` foreign key (SQLSTATE 23503).
        sqlx::Error::Database(db_err) if db_err.is_foreign_key_violation() => {
            CategoryRepositoryError::ReferencedByTransactions
        }
        sqlx::Error::Database(db_err) if db_err.is_unique_violation() => {
            if db_err.constraint() == Some(NAME_CONSTRAINT) {
                CategoryRepositoryError::DuplicateName
            } else {
                CategoryRepositoryError::Storage(err.to_string())
            }
        }
        sqlx::Error::RowNotFound => CategoryRepositoryError::NotFound,
        _ => CategoryRepositoryError::Storage(err.to_string()),
    }
}

/// Maps a `categories` row to the [`Category`] aggregate.
fn row_to_category(row: &sqlx::postgres::PgRow) -> Result<Category, sqlx::Error> {
    let id: Uuid = row.try_get("id")?;
    let name: String = row.try_get("name")?;
    let type_text: String = row.try_get("type")?;
    let is_predefined: bool = row.try_get("is_predefined")?;
    let created_at: i64 = row.try_get("created_at")?;
    Ok(Category::reconstitute(
        decode(CategoryId::from_str(&id.to_string()))?,
        decode(CategoryName::new(name))?,
        decode(CategoryType::from_str(&type_text))?,
        is_predefined,
        created_at as u64,
    ))
}

#[async_trait]
impl CategoryRepository for PgCategoryRepository {
    async fn save(&self, category: &Category) -> Result<(), CategoryRepositoryError> {
        sqlx::query(
            "INSERT INTO categories (id, name, type, is_predefined, created_at) \
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(category.id().as_uuid())
        .bind(category.name().as_str())
        .bind(category.category_type().as_str())
        .bind(category.is_predefined())
        .bind(category.created_at() as i64)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        Ok(())
    }

    async fn find_by_id(
        &self,
        id: CategoryId,
    ) -> Result<Option<Category>, CategoryRepositoryError> {
        let row = sqlx::query(
            "SELECT id, name, type, is_predefined, created_at FROM categories WHERE id = $1",
        )
        .bind(id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        row.map(|r| row_to_category(&r))
            .transpose()
            .map_err(|e| CategoryRepositoryError::Storage(e.to_string()))
    }

    async fn find_by_name(
        &self,
        name: &CategoryName,
    ) -> Result<Option<Category>, CategoryRepositoryError> {
        let row = sqlx::query(
            "SELECT id, name, type, is_predefined, created_at FROM categories WHERE name = $1",
        )
        .bind(name.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        row.map(|r| row_to_category(&r))
            .transpose()
            .map_err(|e| CategoryRepositoryError::Storage(e.to_string()))
    }

    async fn list_all(&self) -> Result<Vec<Category>, CategoryRepositoryError> {
        let rows = sqlx::query(
            "SELECT id, name, type, is_predefined, created_at FROM categories \
             ORDER BY is_predefined DESC, name ASC, id ASC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_error)?;
        rows.iter()
            .map(row_to_category)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| CategoryRepositoryError::Storage(e.to_string()))
    }

    async fn update(&self, category: &Category) -> Result<(), CategoryRepositoryError> {
        let result = sqlx::query("UPDATE categories SET name = $2, type = $3 WHERE id = $1")
            .bind(category.id().as_uuid())
            .bind(category.name().as_str())
            .bind(category.category_type().as_str())
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_error)?;
        if result.rows_affected() == 0 {
            return Err(CategoryRepositoryError::NotFound);
        }
        Ok(())
    }

    async fn delete(&self, id: CategoryId) -> Result<(), CategoryRepositoryError> {
        let result = sqlx::query("DELETE FROM categories WHERE id = $1")
            .bind(id.as_uuid())
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_error)?;
        if result.rows_affected() == 0 {
            return Err(CategoryRepositoryError::NotFound);
        }
        Ok(())
    }
}

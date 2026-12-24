//! Integration tests for the Postgres category repository (port + adapter +
//! seeded migrations).
//!
//! These tests need a reachable Postgres database. Point `DATABASE_URL` at
//! one, e.g.:
//!
//! ```text
//! DATABASE_URL=postgres://postgres@localhost:5432/fambank_test cargo test
//! ```
//!
//! When `DATABASE_URL` is unset the tests skip themselves instead of
//! failing, so `cargo test` stays green on machines without Postgres. When
//! `DATABASE_URL` *is* set, a broken connection or migration is a hard
//! failure.

use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use uuid::Uuid;

use fambank_backend::adapters::postgres::{run_migrations, PgCategoryRepository};
use fambank_backend::domain::category::{
    Category, CategoryId, CategoryName, CategoryRepository, CategoryRepositoryError, CategoryType,
};

/// Connects to the database named by `DATABASE_URL` and applies the
/// migrations. Returns `None` (=> tests skip) when `DATABASE_URL` is unset;
/// panics when it is set but the database cannot be reached or migrated.
async fn test_pool() -> Option<PgPool> {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set: skipping Postgres category repository tests");
        return None;
    };
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&url)
        .await
        .expect("DATABASE_URL must point at a reachable Postgres");
    run_migrations(&pool)
        .await
        .expect("migrations must apply cleanly");
    Some(pool)
}

fn fresh_category(name: impl Into<String>, category_type: CategoryType) -> Category {
    Category::create(
        CategoryName::new(name).expect("valid name"),
        category_type,
        1_700_000_000,
    )
}

fn fresh_name() -> CategoryName {
    CategoryName::new(format!("Custom-{}", Uuid::new_v4())).expect("valid name")
}

/// The names of the 8 predefined expense categories + 1 income category.
const PREDEFINED_EXPENSES: [&str; 8] = [
    "Food",
    "Transport",
    "Clothes",
    "Housing",
    "Leisure",
    "Health",
    "Education",
    "Other",
];
const PREDEFINED_INCOME: &str = "Salary";

// ------------------------------------------------------------------- seed ----

#[tokio::test]
async fn migrations_seed_the_nine_predefined_categories() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let categories = PgCategoryRepository::new(pool);

    let all = categories.list_all().await.expect("list categories");
    let predefined: Vec<_> = all.iter().filter(|c| c.is_predefined()).collect();
    assert_eq!(predefined.len(), 9, "8 expense + 1 income predefined");

    for name in PREDEFINED_EXPENSES {
        let found = predefined
            .iter()
            .find(|c| c.name().as_str() == name)
            .unwrap_or_else(|| panic!("missing predefined expense category {name}"));
        assert_eq!(found.category_type(), CategoryType::Expense);
    }
    let salary = predefined
        .iter()
        .find(|c| c.name().as_str() == PREDEFINED_INCOME)
        .expect("missing predefined income category Salary");
    assert_eq!(salary.category_type(), CategoryType::Income);
}

// -------------------------------------------------------------- crud tests ----

#[tokio::test]
async fn saved_category_can_be_found_by_id_and_by_name() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let categories = PgCategoryRepository::new(pool);
    let category = fresh_category(fresh_name().as_str(), CategoryType::Expense);

    categories.save(&category).await.expect("save category");

    let by_id = categories
        .find_by_id(category.id())
        .await
        .expect("find by id")
        .expect("category must exist");
    assert_eq!(by_id, category);

    let by_name = categories
        .find_by_name(category.name())
        .await
        .expect("find by name")
        .expect("category must exist");
    assert_eq!(by_name, category);
}

#[tokio::test]
async fn find_by_id_and_name_return_none_for_unknown_category() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let categories = PgCategoryRepository::new(pool);

    assert!(categories
        .find_by_id(CategoryId::new())
        .await
        .expect("find by id")
        .is_none());
    assert!(categories
        .find_by_name(&fresh_name())
        .await
        .expect("find by name")
        .is_none());
}

#[tokio::test]
async fn saving_a_second_category_with_the_same_name_is_a_conflict() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let categories = PgCategoryRepository::new(pool);
    let name = fresh_name();
    let first = fresh_category(name.as_str(), CategoryType::Expense);
    let second = fresh_category(name.as_str(), CategoryType::Income);

    categories.save(&first).await.expect("first save");
    let err = categories
        .save(&second)
        .await
        .expect_err("duplicate name must fail");
    assert_eq!(err, CategoryRepositoryError::DuplicateName);
}

#[tokio::test]
async fn saving_a_category_with_a_predefined_name_is_a_conflict() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let categories = PgCategoryRepository::new(pool);
    let clash = fresh_category("Food", CategoryType::Expense);

    let err = categories
        .save(&clash)
        .await
        .expect_err("seeded name must be taken");
    assert_eq!(err, CategoryRepositoryError::DuplicateName);
}

#[tokio::test]
async fn list_all_returns_predefined_and_custom_categories_predefined_first() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let categories = PgCategoryRepository::new(pool);
    let custom = fresh_category(fresh_name().as_str(), CategoryType::Income);
    categories.save(&custom).await.expect("save custom");

    let all = categories.list_all().await.expect("list all");
    assert!(all.len() >= 10, "9 seeded + at least the custom one");
    assert!(
        all.iter().take(9).all(Category::is_predefined),
        "predefined categories come first, got {all:?}"
    );
    assert!(all.iter().any(|c| c.id() == custom.id()));
}

#[tokio::test]
async fn update_renames_a_category() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let categories = PgCategoryRepository::new(pool);
    let old_name = fresh_name();
    let mut category = fresh_category(old_name.as_str(), CategoryType::Expense);
    categories.save(&category).await.expect("save category");

    let new_name = fresh_name();
    category.rename(new_name.clone());
    categories.update(&category).await.expect("update category");

    let reloaded = categories
        .find_by_id(category.id())
        .await
        .expect("find by id")
        .expect("category must exist");
    assert_eq!(reloaded.name(), &new_name);
    assert_eq!(reloaded, category);
    // The old name is free again.
    assert!(categories
        .find_by_name(&old_name)
        .await
        .expect("find by name")
        .is_none());
}

#[tokio::test]
async fn updating_an_unknown_category_is_not_found() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let categories = PgCategoryRepository::new(pool);
    let ghost = fresh_category(fresh_name().as_str(), CategoryType::Expense);

    let err = categories.update(&ghost).await.expect_err("must fail");
    assert_eq!(err, CategoryRepositoryError::NotFound);
}

#[tokio::test]
async fn delete_removes_a_category() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let categories = PgCategoryRepository::new(pool);
    let category = fresh_category(fresh_name().as_str(), CategoryType::Expense);
    categories.save(&category).await.expect("save category");

    categories
        .delete(category.id())
        .await
        .expect("delete category");

    assert!(categories
        .find_by_id(category.id())
        .await
        .expect("find by id")
        .is_none());
}

#[tokio::test]
async fn deleting_an_unknown_category_is_not_found() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let categories = PgCategoryRepository::new(pool);

    let err = categories
        .delete(CategoryId::new())
        .await
        .expect_err("must fail");
    assert_eq!(err, CategoryRepositoryError::NotFound);
}

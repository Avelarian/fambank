//! Integration tests for the Postgres repository layer (ports + adapter +
//! migrations).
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

use std::str::FromStr;

use chrono::NaiveDate;
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use fambank_backend::adapters::postgres::{
    run_migrations, PgCategoryRepository, PgTransactionRepository, PgUserRepository,
};
use fambank_backend::domain::category::{CategoryId, CategoryRepository, CategoryRepositoryError};
use fambank_backend::domain::transaction::{
    Money, Note, Transaction, TransactionId, TransactionType,
};
use fambank_backend::domain::user::{Email, PasswordHash, User, UserId};
use fambank_backend::ports::{RepositoryError, TransactionRepository, UserRepository};

/// Predefined category ids seeded by the categories migration.
const FOOD_ID: &str = "00000000-0000-0000-0000-000000000001";
const SALARY_ID: &str = "00000000-0000-0000-0000-000000000009";

fn food_category_id() -> CategoryId {
    CategoryId::from_str(FOOD_ID).expect("valid UUID")
}

/// Connects to the database named by `DATABASE_URL` and applies the
/// migrations. Returns `None` (=> tests skip) when `DATABASE_URL` is unset;
/// panics when it is set but the database cannot be reached or migrated.
async fn test_pool() -> Option<PgPool> {
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL not set: skipping Postgres repository tests");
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

fn fresh_email() -> Email {
    Email::new(format!("test-{}@example.com", Uuid::new_v4())).expect("valid email")
}

fn fresh_user(email: Email) -> User {
    User::new(
        UserId::new(),
        email,
        PasswordHash::new("$argon2id$v=19$hash").expect("non-empty hash"),
        1_700_000_000,
    )
}

fn fresh_transaction(user_id: UserId, cents: i64, year: i32, month: u32, day: u32) -> Transaction {
    fresh_transaction_with_category(user_id, cents, Some(food_category_id()), year, month, day)
}

fn fresh_transaction_with_category(
    user_id: UserId,
    cents: i64,
    category_id: Option<CategoryId>,
    year: i32,
    month: u32,
    day: u32,
) -> Transaction {
    Transaction::create(
        user_id,
        Money::from_cents(cents),
        category_id,
        Note::new("note").expect("valid note"),
        NaiveDate::from_ymd_opt(year, month, day).expect("valid date"),
        if cents >= 0 {
            TransactionType::Income
        } else {
            TransactionType::Expense
        },
    )
    .expect("non-zero amount")
}

// ------------------------------------------------------------------ users ----

#[tokio::test]
async fn saved_user_can_be_found_by_email_and_by_id() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let users = PgUserRepository::new(pool.clone());
    let user = fresh_user(fresh_email());

    users.save(&user).await.expect("save user");

    let by_email = users
        .find_by_email(user.email())
        .await
        .expect("find by email")
        .expect("user must exist");
    assert_eq!(by_email, user);

    let by_id = users
        .find_by_id(user.id())
        .await
        .expect("find by id")
        .expect("user must exist");
    assert_eq!(by_id, user);
}

#[tokio::test]
async fn find_by_email_and_id_return_none_for_unknown_user() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let users = PgUserRepository::new(pool);
    let unknown = UserId::new();

    assert!(users
        .find_by_id(unknown)
        .await
        .expect("find by id")
        .is_none());
    assert!(users
        .find_by_email(&fresh_email())
        .await
        .expect("find by email")
        .is_none());
}

#[tokio::test]
async fn saving_a_second_user_with_the_same_email_is_a_conflict() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let users = PgUserRepository::new(pool);
    let email = fresh_email();
    let first = fresh_user(email.clone());
    let second = fresh_user(email);

    users.save(&first).await.expect("first save");
    let err = users.save(&second).await.expect_err("duplicate must fail");
    assert_eq!(err, RepositoryError::DuplicateEmail);
}

// ----------------------------------------------------------- transactions ----

#[tokio::test]
async fn saved_transactions_are_listed_for_their_owner_newest_first() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let users = PgUserRepository::new(pool.clone());
    let transactions = PgTransactionRepository::new(pool);
    let user = fresh_user(fresh_email());
    users.save(&user).await.expect("save user");

    let older = fresh_transaction(user.id(), -1000, 2024, 1, 10);
    let newer = fresh_transaction(user.id(), 5000, 2024, 3, 1);
    let middle = fresh_transaction(user.id(), -250, 2024, 2, 15);
    // Save out of order on purpose.
    for tx in [&middle, &newer, &older] {
        transactions.save(tx).await.expect("save transaction");
    }

    let list = transactions
        .list_for_user(user.id())
        .await
        .expect("list transactions");
    let ids: Vec<_> = list.iter().map(Transaction::id).collect();
    assert_eq!(ids, vec![newer.id(), middle.id(), older.id()]);

    let roundtrip = &list[0];
    assert_eq!(roundtrip, &newer);
    assert_eq!(roundtrip.user_id(), user.id());
    assert_eq!(roundtrip.amount(), Money::from_cents(5000));
    assert_eq!(roundtrip.category_id(), Some(food_category_id()));
    assert_eq!(roundtrip.transaction_type(), TransactionType::Income);
    assert_eq!(
        roundtrip.date(),
        NaiveDate::from_ymd_opt(2024, 3, 1).unwrap()
    );
}

#[tokio::test]
async fn list_for_user_only_returns_the_callers_transactions() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let users = PgUserRepository::new(pool.clone());
    let transactions = PgTransactionRepository::new(pool);

    let alice = fresh_user(fresh_email());
    let bob = fresh_user(fresh_email());
    users.save(&alice).await.expect("save alice");
    users.save(&bob).await.expect("save bob");

    let alices_tx = fresh_transaction(alice.id(), -100, 2024, 5, 1);
    let bobs_tx = fresh_transaction(bob.id(), 200, 2024, 5, 2);
    transactions.save(&alices_tx).await.expect("save alice tx");
    transactions.save(&bobs_tx).await.expect("save bob tx");

    let alices_list = transactions
        .list_for_user(alice.id())
        .await
        .expect("list alice");
    assert_eq!(alices_list, vec![alices_tx]);

    let bobs_list = transactions
        .list_for_user(bob.id())
        .await
        .expect("list bob");
    assert_eq!(bobs_list, vec![bobs_tx]);
}

// -------------------------------------------------------------- migrations ----

#[tokio::test]
async fn run_migrations_is_idempotent() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    // `test_pool` already ran the migrations once; running them again must
    // be a no-op, not an error.
    run_migrations(&pool)
        .await
        .expect("re-running migrations must be safe");
}

// ------------------------------------------------------------ error mapping ----

#[tokio::test]
async fn saving_a_transaction_for_an_unknown_user_is_a_storage_error() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let transactions = PgTransactionRepository::new(pool);
    let orphan = fresh_transaction(UserId::new(), -100, 2024, 6, 1);

    let err = transactions
        .save(&orphan)
        .await
        .expect_err("FK violation must fail");
    assert!(
        matches!(err, RepositoryError::Storage(_)),
        "foreign-key violations must surface as Storage, got {err:?}"
    );
}

// ------------------------------------------------- category_id (spec 002 T2) ----

#[tokio::test]
async fn saving_a_transaction_with_an_unknown_category_id_is_a_storage_error() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let users = PgUserRepository::new(pool.clone());
    let transactions = PgTransactionRepository::new(pool);
    let user = fresh_user(fresh_email());
    users.save(&user).await.expect("save user");

    let unknown_category = CategoryId::new();
    let tx = fresh_transaction_with_category(user.id(), -100, Some(unknown_category), 2024, 6, 1);
    let err = transactions
        .save(&tx)
        .await
        .expect_err("category FK violation must fail");
    assert!(
        matches!(err, RepositoryError::Storage(_)),
        "category_id FK violations must surface as Storage, got {err:?}"
    );
}

#[tokio::test]
async fn a_transaction_without_a_category_roundtrips_as_null() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let users = PgUserRepository::new(pool.clone());
    let transactions = PgTransactionRepository::new(pool);
    let user = fresh_user(fresh_email());
    users.save(&user).await.expect("save user");

    let tx = fresh_transaction_with_category(user.id(), -100, None, 2024, 6, 1);
    transactions.save(&tx).await.expect("save transaction");

    let list = transactions
        .list_for_user(user.id())
        .await
        .expect("list transactions");
    assert_eq!(list, vec![tx]);
    assert_eq!(list[0].category_id(), None);
}

#[tokio::test]
async fn transactions_schema_has_category_id_fk_and_no_free_text_category() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    // The free-text `category` column must be gone.
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT column_name FROM information_schema.columns \
         WHERE table_name = 'transactions' ORDER BY column_name",
    )
    .fetch_all(&pool)
    .await
    .expect("columns query");
    assert!(
        !columns.iter().any(|c| c == "category"),
        "the free-text category column must be dropped, got {columns:?}"
    );
    assert!(
        columns.iter().any(|c| c == "category_id"),
        "category_id column must exist, got {columns:?}"
    );

    // category_id must be nullable (uncategorized transactions) ...
    let nullable: Option<String> = sqlx::query_scalar(
        "SELECT is_nullable FROM information_schema.columns \
         WHERE table_name = 'transactions' AND column_name = 'category_id'",
    )
    .fetch_optional(&pool)
    .await
    .expect("nullable query")
    .expect("category_id column exists");
    assert_eq!(nullable.as_deref(), Some("YES"));

    // ... and reference categories(id) with ON DELETE RESTRICT.
    let fk: Option<(String, String)> = sqlx::query_as(
        "SELECT rc.delete_rule, kcu.column_name \
         FROM information_schema.table_constraints tc \
         JOIN information_schema.referential_constraints rc \
           ON tc.constraint_name = rc.constraint_name \
         JOIN information_schema.key_column_usage kcu \
           ON tc.constraint_name = kcu.constraint_name \
         WHERE tc.table_name = 'transactions' AND tc.constraint_type = 'FOREIGN KEY' \
           AND kcu.column_name = 'category_id'",
    )
    .fetch_optional(&pool)
    .await
    .expect("fk query");
    let (delete_rule, column) = fk.expect("category_id must have a foreign key");
    assert_eq!(column, "category_id");
    assert_eq!(
        delete_rule, "RESTRICT",
        "deleting a referenced category must be blocked"
    );
}

#[tokio::test]
async fn deleting_a_category_referenced_by_transactions_is_blocked() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let users = PgUserRepository::new(pool.clone());
    let transactions = PgTransactionRepository::new(pool.clone());
    let categories = PgCategoryRepository::new(pool);
    let user = fresh_user(fresh_email());
    users.save(&user).await.expect("save user");

    let tx = fresh_transaction_with_category(user.id(), -100, Some(food_category_id()), 2024, 6, 1);
    transactions.save(&tx).await.expect("save transaction");

    let err = categories
        .delete(food_category_id())
        .await
        .expect_err("deleting a referenced category must fail");
    assert!(
        matches!(err, CategoryRepositoryError::ReferencedByTransactions),
        "the ON DELETE RESTRICT FK violation must surface as ReferencedByTransactions, got {err:?}"
    );

    // The category and the transaction are both still there.
    let category = categories
        .find_by_id(food_category_id())
        .await
        .expect("find category")
        .expect("category must still exist");
    assert_eq!(category.id(), food_category_id());
    let list = transactions
        .list_for_user(user.id())
        .await
        .expect("list transactions");
    assert_eq!(list, vec![tx]);
}

#[tokio::test]
async fn the_category_id_migration_backfills_legacy_categories_case_insensitively() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    // Replay the legacy (pre-T2) schema plus the T2 migration inside a
    // transaction that is rolled back at the end, so the shared test
    // database is left untouched.
    let mut tx = pool.begin().await.expect("begin transaction");

    // Recreate the legacy shape: free-text category, no category_id.
    sqlx::query("ALTER TABLE transactions DROP COLUMN category_id")
        .execute(&mut *tx)
        .await
        .expect("drop category_id");
    sqlx::query("ALTER TABLE transactions ADD COLUMN category TEXT NOT NULL DEFAULT ''")
        .execute(&mut *tx)
        .await
        .expect("add legacy category");

    let user_id = UserId::new().as_uuid();
    sqlx::query(
        "INSERT INTO users (id, email, password_hash, created_at) \
         VALUES ($1, $2, $3, $4)",
    )
    .bind(user_id)
    .bind(format!("legacy-{}@example.com", Uuid::new_v4()))
    .bind("$argon2id$v=19$hash")
    .bind(1_700_000_000_i64)
    .execute(&mut *tx)
    .await
    .expect("insert legacy user");

    // Legacy rows: mixed-case matches of predefined names + an unmatched one.
    let legacy_rows = [
        ("food", Some(FOOD_ID)),        // lowercase match
        ("FOOD", Some(FOOD_ID)),        // uppercase match
        ("  Salary ", Some(SALARY_ID)), // padded income match
        ("video-games", None),          // no predefined match -> NULL
    ];
    for (i, (category, _)) in legacy_rows.iter().enumerate() {
        sqlx::query(
            "INSERT INTO transactions (id, user_id, amount_cents, category, note, date, type) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(Uuid::new_v4())
        .bind(user_id)
        .bind(-(i as i64 + 1) * 100)
        .bind(*category)
        .bind("legacy note")
        .bind(NaiveDate::from_ymd_opt(2024, 1, i as u32 + 1).unwrap())
        .bind("expense")
        .execute(&mut *tx)
        .await
        .expect("insert legacy transaction");
    }

    // Apply the real T2 migration file verbatim.
    let migration_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/migrations/20250103000000_transactions_category_id.sql"
    );
    let migration_sql = std::fs::read_to_string(migration_path).expect("migration file exists");
    sqlx::raw_sql(&migration_sql)
        .execute(&mut *tx)
        .await
        .expect("T2 migration must apply on the legacy schema");

    // The migration dropped the free-text column inside this transaction.
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT column_name FROM information_schema.columns \
         WHERE table_name = 'transactions' AND column_name IN ('category', 'category_id')",
    )
    .fetch_all(&mut *tx)
    .await
    .expect("columns query");
    assert_eq!(columns, vec!["category_id".to_string()]);

    let rows = sqlx::query(
        "SELECT category_id FROM transactions WHERE user_id = $1 ORDER BY amount_cents",
    )
    .bind(user_id)
    .fetch_all(&mut *tx)
    .await
    .expect("select backfilled category_id");
    let mapped: Vec<Option<String>> = rows
        .iter()
        .map(|row| {
            let id: Option<Uuid> = row.try_get("category_id").expect("category_id column");
            id.map(|u| u.to_string())
        })
        .collect();
    // Ordered by amount_cents ASC: -400 (video-games), -300 (  Salary ), -200 (FOOD), -100 (food).
    assert_eq!(
        mapped,
        vec![
            None,
            Some(SALARY_ID.to_string()),
            Some(FOOD_ID.to_string()),
            Some(FOOD_ID.to_string()),
        ],
        "case-insensitive backfill against predefined categories, NULL when unmatched"
    );

    tx.rollback().await.expect("rollback replay transaction");

    // After rollback the real schema is intact: category_id still there.
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT column_name FROM information_schema.columns \
         WHERE table_name = 'transactions' AND column_name IN ('category', 'category_id')",
    )
    .fetch_all(&pool)
    .await
    .expect("columns query");
    assert_eq!(columns, vec!["category_id".to_string()]);
}

// ------------------------------------- monthly_summaries (spec 002, ticket T4) ----

#[tokio::test]
async fn monthly_summaries_schema_exists_with_the_expected_columns() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let columns: Vec<(String, String)> = sqlx::query_as(
        "SELECT column_name, is_nullable FROM information_schema.columns \
         WHERE table_name = 'monthly_summaries' ORDER BY column_name",
    )
    .fetch_all(&pool)
    .await
    .expect("columns query");
    let names: Vec<&str> = columns.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "category_id",
            "month",
            "total_cents",
            "transaction_count",
            "user_id"
        ]
    );
    let nullable: std::collections::HashMap<&str, &str> = columns
        .iter()
        .map(|(n, v)| (n.as_str(), v.as_str()))
        .collect();
    assert_eq!(
        nullable["category_id"], "YES",
        "uncategorized rows are NULL"
    );
    assert_eq!(nullable["month"], "NO");
    assert_eq!(nullable["total_cents"], "NO");
    assert_eq!(nullable["transaction_count"], "NO");
    assert_eq!(nullable["user_id"], "NO");

    // One summary row per (user, month, category), including NULL categories.
    let unique_indexes: Vec<String> = sqlx::query_scalar(
        "SELECT indexdef FROM pg_indexes \
         WHERE tablename = 'monthly_summaries' AND indexname = 'monthly_summaries_user_month_category_uidx'",
    )
    .fetch_all(&pool)
    .await
    .expect("index query");
    assert_eq!(unique_indexes.len(), 1);
    assert!(unique_indexes[0].contains("COALESCE(category_id"));
}

#[tokio::test]
async fn saving_a_transaction_upserts_its_monthly_summary_atomically() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let users = PgUserRepository::new(pool.clone());
    let transactions = PgTransactionRepository::new(pool.clone());
    let user = fresh_user(fresh_email());
    users.save(&user).await.expect("save user");

    let food = food_category_id();
    let tx1 = fresh_transaction_with_category(user.id(), -1000, Some(food), 2024, 6, 1);
    let tx2 = fresh_transaction_with_category(user.id(), -550, Some(food), 2024, 6, 20);
    let other_month = fresh_transaction_with_category(user.id(), -700, Some(food), 2024, 7, 1);
    let uncategorized = fresh_transaction_with_category(user.id(), -100, None, 2024, 6, 2);
    let income =
        fresh_transaction_with_category(user.id(), 50000, Some(salary_category_id()), 2024, 6, 1);
    for tx in [&tx1, &tx2, &other_month, &uncategorized, &income] {
        transactions.save(tx).await.expect("save transaction");
    }

    let rows: Vec<(String, Option<Uuid>, i64, i64)> = sqlx::query_as(
        "SELECT month, category_id, total_cents, transaction_count \
         FROM monthly_summaries WHERE user_id = $1 ORDER BY month, category_id",
    )
    .bind(user.id().as_uuid())
    .fetch_all(&pool)
    .await
    .expect("summary query");

    let june_food = rows
        .iter()
        .find(|(m, c, _, _)| m == "2024-06" && *c == Some(food.as_uuid()))
        .expect("june food summary");
    assert_eq!(june_food.2, -1550, "amounts accumulate on the same row");
    assert_eq!(june_food.3, 2);
    let july_food = rows
        .iter()
        .find(|(m, c, _, _)| m == "2024-07" && *c == Some(food.as_uuid()))
        .expect("july food summary");
    assert_eq!(july_food.2, -700);
    assert_eq!(july_food.3, 1);
    let june_none = rows
        .iter()
        .find(|(m, c, _, _)| m == "2024-06" && c.is_none())
        .expect("uncategorized rows use a NULL category_id");
    assert_eq!(june_none.2, -100);
    assert_eq!(june_none.3, 1);
    assert_eq!(rows.len(), 4, "one row per (month, category)");
}

#[tokio::test]
async fn deleting_a_transaction_retracts_its_monthly_summary_atomically() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let users = PgUserRepository::new(pool.clone());
    let transactions = PgTransactionRepository::new(pool.clone());
    let user = fresh_user(fresh_email());
    users.save(&user).await.expect("save user");

    let food = food_category_id();
    let tx1 = fresh_transaction_with_category(user.id(), -1000, Some(food), 2024, 6, 1);
    let tx2 = fresh_transaction_with_category(user.id(), -550, Some(food), 2024, 6, 20);
    transactions.save(&tx1).await.expect("save tx1");
    transactions.save(&tx2).await.expect("save tx2");

    transactions
        .delete(user.id(), tx1.id())
        .await
        .expect("delete tx1");

    let row: Option<(i64, i64)> = sqlx::query_as(
        "SELECT total_cents, transaction_count FROM monthly_summaries \
         WHERE user_id = $1 AND month = '2024-06' AND category_id = $2",
    )
    .bind(user.id().as_uuid())
    .bind(food.as_uuid())
    .fetch_optional(&pool)
    .await
    .expect("summary query");
    assert_eq!(row, Some((-550, 1)), "only tx2 remains in the summary");

    // Deleting the last transaction of a (month, category) drops the row.
    transactions
        .delete(user.id(), tx2.id())
        .await
        .expect("delete tx2");
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM monthly_summaries WHERE user_id = $1 AND month = '2024-06'",
    )
    .bind(user.id().as_uuid())
    .fetch_one(&pool)
    .await
    .expect("count query");
    assert_eq!(count, 0, "zero-count summary rows are removed");

    // The transactions themselves are gone too.
    let remaining = transactions
        .list_for_user(user.id())
        .await
        .expect("list transactions");
    assert!(remaining.is_empty());
}

#[tokio::test]
async fn delete_returns_not_found_for_an_unknown_or_foreign_transaction() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let users = PgUserRepository::new(pool.clone());
    let transactions = PgTransactionRepository::new(pool.clone());
    let alice = fresh_user(fresh_email());
    let bob = fresh_user(fresh_email());
    users.save(&alice).await.expect("save alice");
    users.save(&bob).await.expect("save bob");
    let bobs_tx = fresh_transaction(bob.id(), -100, 2024, 6, 1);
    transactions.save(&bobs_tx).await.expect("save bob tx");

    let err = transactions
        .delete(alice.id(), bobs_tx.id())
        .await
        .expect_err("deleting another user's transaction must fail");
    assert_eq!(err, RepositoryError::NotFound);

    let err = transactions
        .delete(bob.id(), TransactionId::new())
        .await
        .expect_err("deleting an unknown transaction must fail");
    assert_eq!(err, RepositoryError::NotFound);

    // Bob's transaction is untouched.
    let list = transactions
        .list_for_user(bob.id())
        .await
        .expect("list bob");
    assert_eq!(list, vec![bobs_tx]);
}

#[tokio::test]
async fn pg_metrics_repository_reads_only_the_monthly_summaries() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    use fambank_backend::adapters::postgres::PgMetricsRepository;
    use fambank_backend::domain::metrics::{MetricsRepository, Month};

    let users = PgUserRepository::new(pool.clone());
    let transactions = PgTransactionRepository::new(pool.clone());
    let metrics = PgMetricsRepository::new(pool);
    let alice = fresh_user(fresh_email());
    let bob = fresh_user(fresh_email());
    users.save(&alice).await.expect("save alice");
    users.save(&bob).await.expect("save bob");

    let food = food_category_id();
    let salary = salary_category_id();
    for tx in [
        fresh_transaction_with_category(alice.id(), 50000, Some(salary), 2024, 6, 1),
        fresh_transaction_with_category(alice.id(), -1000, Some(food), 2024, 6, 2),
        fresh_transaction_with_category(alice.id(), -550, Some(food), 2024, 6, 20),
        fresh_transaction_with_category(alice.id(), -700, Some(food), 2024, 5, 15),
        fresh_transaction_with_category(alice.id(), -100, None, 2024, 6, 3),
        fresh_transaction_with_category(bob.id(), -9999, Some(food), 2024, 6, 4),
    ] {
        transactions.save(&tx).await.expect("save transaction");
    }

    let june = Month::new(2024, 6).unwrap();

    // Spending by category: only alice's rows, biggest spending first.
    let spending = metrics
        .spending_by_category(alice.id(), june)
        .await
        .expect("spending by category");
    assert_eq!(spending.len(), 2, "uncategorized rows are excluded");
    assert_eq!(spending[0].category_id(), food);
    assert_eq!(spending[0].total_cents(), -1550);
    assert_eq!(spending[0].transaction_count(), 2);
    assert_eq!(spending[1].category_id(), salary);
    assert_eq!(spending[1].total_cents(), 50000);

    // Monthly totals include the uncategorized row in the count.
    let totals = metrics
        .totals_for_month(alice.id(), june)
        .await
        .expect("totals for month");
    assert_eq!(totals.income_cents(), 50000);
    assert_eq!(totals.expense_cents(), -1650);
    assert_eq!(totals.net_cents(), 48350);
    assert_eq!(totals.transaction_count(), 4);

    // Per-user scoping.
    let bobs_totals = metrics
        .totals_for_month(bob.id(), june)
        .await
        .expect("bob totals");
    assert_eq!(bobs_totals.expense_cents(), -9999);
    assert_eq!(bobs_totals.transaction_count(), 1);

    // Category trends over a month window.
    let window = vec![Month::new(2024, 5).unwrap(), june];
    let trends = metrics
        .category_monthly_totals(alice.id(), food, &window)
        .await
        .expect("category trends");
    assert_eq!(trends.len(), 2);
    assert_eq!(trends[0].month(), Month::new(2024, 5).unwrap());
    assert_eq!(trends[0].total_cents(), -700);
    assert_eq!(trends[1].month(), june);
    assert_eq!(trends[1].total_cents(), -1550);

    // A month without transactions is simply absent (the service zero-fills).
    let empty = metrics
        .totals_for_month(alice.id(), Month::new(2024, 1).unwrap())
        .await
        .expect("empty month totals");
    assert_eq!(empty.transaction_count(), 0);
    assert_eq!(empty.net_cents(), 0);
}

fn salary_category_id() -> CategoryId {
    CategoryId::from_str(SALARY_ID).expect("valid UUID")
}

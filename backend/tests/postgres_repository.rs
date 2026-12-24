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
use sqlx::{Connection as _, PgPool};
use uuid::Uuid;

use fambank_backend::adapters::postgres::{
    run_migrations, PgTransactionRepository, PgUserRepository,
};
use fambank_backend::domain::category::CategoryId;
use fambank_backend::domain::transaction::{Money, Note, Transaction, TransactionType};
use fambank_backend::domain::user::{Email, PasswordHash, User, UserId};
use fambank_backend::ports::{RepositoryError, TransactionRepository, UserRepository};

/// The predefined `Food` expense category seeded by the migrations.
const FOOD_CATEGORY_ID: &str = "00000000-0000-0000-0000-000000000001";
/// The predefined `Transport` expense category seeded by the migrations.
const TRANSPORT_CATEGORY_ID: &str = "00000000-0000-0000-0000-000000000002";

fn predefined_category_id(id: &str) -> CategoryId {
    CategoryId::from_str(id).expect("seeded category ids are valid UUIDs")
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
    fresh_transaction_with_category(
        user_id,
        Some(predefined_category_id(FOOD_CATEGORY_ID)),
        cents,
        year,
        month,
        day,
    )
}

fn fresh_transaction_with_category(
    user_id: UserId,
    category_id: Option<CategoryId>,
    cents: i64,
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
    assert_eq!(
        roundtrip.category_id(),
        Some(predefined_category_id(FOOD_CATEGORY_ID))
    );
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

    let orphan_category =
        fresh_transaction_with_category(user.id(), Some(CategoryId::new()), -100, 2024, 6, 1);
    let err = transactions
        .save(&orphan_category)
        .await
        .expect_err("category FK violation must fail");
    assert!(
        matches!(err, RepositoryError::Storage(_)),
        "category FK violations must surface as Storage, got {err:?}"
    );
}

#[tokio::test]
async fn a_transaction_without_a_category_id_roundtrips_as_none() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let users = PgUserRepository::new(pool.clone());
    let transactions = PgTransactionRepository::new(pool);
    let user = fresh_user(fresh_email());
    users.save(&user).await.expect("save user");

    let uncategorized = fresh_transaction_with_category(user.id(), None, -100, 2024, 6, 1);
    transactions
        .save(&uncategorized)
        .await
        .expect("save uncategorized transaction");

    let list = transactions
        .list_for_user(user.id())
        .await
        .expect("list transactions");
    assert_eq!(list, vec![uncategorized.clone()]);
    assert_eq!(list[0].category_id(), None);
}

#[tokio::test]
async fn transactions_table_has_category_id_fk_and_no_free_text_category_column() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let columns: Vec<(String, bool)> = sqlx::query_as(
        "SELECT column_name, is_nullable::bool FROM information_schema.columns \
         WHERE table_name = 'transactions'",
    )
    .fetch_all(&pool)
    .await
    .expect("columns query");
    let names: Vec<&str> = columns.iter().map(|(n, _)| n.as_str()).collect();
    assert!(
        !names.contains(&"category"),
        "the free-text category column must be gone, got {names:?}"
    );
    let category_id = columns
        .iter()
        .find(|(n, _)| n == "category_id")
        .expect("transactions must have a category_id column");
    assert!(
        category_id.1,
        "category_id must be nullable (uncategorized)"
    );

    // There must be a FK from transactions.category_id to categories.id.
    let fk_count: (i64,) = sqlx::query_as(
        "SELECT count(*) FROM information_schema.table_constraints \
         WHERE table_name = 'transactions' AND constraint_type = 'FOREIGN KEY'",
    )
    .fetch_one(&pool)
    .await
    .expect("fk query");
    assert!(fk_count.0 >= 2, "user_id + category_id FKs expected");
}

#[tokio::test]
async fn deleting_a_category_referenced_by_a_transaction_is_blocked() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let users = PgUserRepository::new(pool.clone());
    let transactions = PgTransactionRepository::new(pool.clone());
    let user = fresh_user(fresh_email());
    users.save(&user).await.expect("save user");
    let tx = fresh_transaction(user.id(), -100, 2024, 6, 1);
    transactions.save(&tx).await.expect("save transaction");

    let result = sqlx::query("DELETE FROM categories WHERE id = $1")
        .bind(predefined_category_id(FOOD_CATEGORY_ID).as_uuid())
        .execute(&pool)
        .await;
    assert!(
        result.is_err(),
        "deleting a referenced category must be blocked by the FK"
    );
}

#[tokio::test]
async fn migration_backfills_category_id_by_case_insensitive_predefined_name_match() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    // Replay the legacy schema + the T2 migration inside a transaction that
    // is rolled back at the end, so the shared test database is untouched.
    // (Postgres DDL is transactional.)
    let mut conn = pool.acquire().await.expect("acquire connection");
    let mut tx = conn.begin().await.expect("begin transaction");

    sqlx::raw_sql("DROP TABLE IF EXISTS transactions")
        .execute(&mut *tx)
        .await
        .expect("drop transactions");
    let legacy = std::fs::read_to_string("migrations/20250101000001_create_transactions.sql")
        .expect("legacy migration file must be readable from the crate root");
    sqlx::raw_sql(&legacy)
        .execute(&mut *tx)
        .await
        .expect("recreate legacy transactions table");

    let user = fresh_user(fresh_email());
    PgUserRepository::new(pool.clone())
        .save(&user)
        .await
        .expect("save user");

    // Legacy free-text categories, inserted with the old column.
    let legacy_rows = [
        ("food", FOOD_CATEGORY_ID), // case-insensitive match
        ("FOOD", FOOD_CATEGORY_ID), // upper case
        ("Transport", TRANSPORT_CATEGORY_ID),
        ("groceries", ""), // no predefined match -> NULL
        ("", ""),          // empty -> NULL
    ];
    for (i, (category, _)) in legacy_rows.iter().enumerate() {
        sqlx::query(
            "INSERT INTO transactions (id, user_id, amount_cents, category, note, date, type) \
             VALUES ($1, $2, $3, $4, 'backfill test', '2024-01-01', 'expense')",
        )
        .bind(Uuid::new_v4())
        .bind(user.id().as_uuid())
        .bind(-(100 + i as i64))
        .bind(*category)
        .execute(&mut *tx)
        .await
        .expect("insert legacy row");
    }

    // Apply the T2 migration (adds category_id, backfills, drops category).
    let t2 = std::fs::read_to_string("migrations/20250103000000_transactions_category_id.sql")
        .expect("T2 migration file must be readable from the crate root");
    sqlx::raw_sql(&t2)
        .execute(&mut *tx)
        .await
        .expect("T2 migration must apply on the legacy schema");

    // After the migration the free-text `category` column is gone; rows are
    // identified by their amount.
    let rows: Vec<(i64, Option<Uuid>)> = sqlx::query_as(
        "SELECT amount_cents, category_id FROM transactions ORDER BY amount_cents DESC",
    )
    .fetch_all(&mut *tx)
    .await
    .expect("select backfilled rows");

    // The free-text column must be gone.
    let column_check: (i64,) = sqlx::query_as(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_name = 'transactions' AND column_name = 'category'",
    )
    .fetch_one(&mut *tx)
    .await
    .expect("column check");
    tx.rollback().await.expect("rollback");

    assert_eq!(column_check.0, 0, "the category column must be dropped");
    let expected = [
        (
            -100,
            Some(predefined_category_id(FOOD_CATEGORY_ID).as_uuid()),
        ), // "food"
        (
            -101,
            Some(predefined_category_id(FOOD_CATEGORY_ID).as_uuid()),
        ), // "FOOD"
        (
            -102,
            Some(predefined_category_id(TRANSPORT_CATEGORY_ID).as_uuid()),
        ), // "Transport"
        (-103, None), // "groceries"
        (-104, None), // ""
    ];
    let actual: Vec<(i64, Option<Uuid>)> = rows;
    assert_eq!(actual, expected, "backfill must match case-insensitively");
}

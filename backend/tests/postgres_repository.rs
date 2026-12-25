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
    run_migrations, PgCategoryRepository, PgMetricsRepository, PgTransactionRepository,
    PgUserRepository,
};
use fambank_backend::domain::category::{CategoryId, CategoryRepository, CategoryRepositoryError};
use fambank_backend::domain::metrics::{MetricsRepository, Month};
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

// ------------------------------------- monthly_summaries (spec 002, T4) ----

/// Predefined Transport category id seeded by the categories migration.
const TRANSPORT_ID: &str = "00000000-0000-0000-0000-000000000002";

/// Reads the raw `monthly_summaries` rows of `user_id` for assertions.
async fn summary_rows(pool: &PgPool, user_id: UserId) -> Vec<(String, Option<String>, i64, i64)> {
    let rows = sqlx::query(
        "SELECT month, category_id::text, total_cents, transaction_count \
         FROM monthly_summaries WHERE user_id = $1 ORDER BY month, category_id NULLS FIRST",
    )
    .bind(user_id.as_uuid())
    .fetch_all(pool)
    .await
    .expect("select monthly_summaries");
    rows.iter()
        .map(|row| {
            (
                row.try_get::<String, _>("month").expect("month"),
                row.try_get::<Option<String>, _>("category_id")
                    .expect("category_id"),
                row.try_get::<i64, _>("total_cents").expect("total_cents"),
                row.try_get::<i64, _>("transaction_count")
                    .expect("transaction_count"),
            )
        })
        .collect()
}

#[tokio::test]
async fn monthly_summaries_table_has_the_expected_shape() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT column_name FROM information_schema.columns \
         WHERE table_name = 'monthly_summaries' ORDER BY column_name",
    )
    .fetch_all(&pool)
    .await
    .expect("columns query");
    for expected in [
        "category_id",
        "month",
        "total_cents",
        "transaction_count",
        "user_id",
    ] {
        assert!(
            columns.iter().any(|c| c == expected),
            "monthly_summaries must have a {expected} column, got {columns:?}"
        );
    }

    // category_id must be nullable (uncategorized transactions) ...
    let nullable: Option<String> = sqlx::query_scalar(
        "SELECT is_nullable FROM information_schema.columns \
         WHERE table_name = 'monthly_summaries' AND column_name = 'category_id'",
    )
    .fetch_optional(&pool)
    .await
    .expect("nullable query")
    .expect("category_id column exists");
    assert_eq!(nullable.as_deref(), Some("YES"));

    // ... and reference categories(id).
    let fk_count: Option<i64> = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM information_schema.table_constraints tc \
         JOIN information_schema.key_column_usage kcu \
           ON tc.constraint_name = kcu.constraint_name \
         WHERE tc.table_name = 'monthly_summaries' AND tc.constraint_type = 'FOREIGN KEY' \
           AND kcu.column_name = 'category_id'",
    )
    .fetch_optional(&pool)
    .await
    .expect("fk query");
    assert_eq!(fk_count, Some(1), "category_id must have a foreign key");
}

#[tokio::test]
async fn saving_transactions_upserts_their_monthly_summary_atomically() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let users = PgUserRepository::new(pool.clone());
    let transactions = PgTransactionRepository::new(pool.clone());
    let user = fresh_user(fresh_email());
    users.save(&user).await.expect("save user");

    // Two Food expenses in 2024-06, one Transport expense in 2024-06, one
    // uncategorized expense in 2024-06 and one Food expense in 2024-05.
    let t1 =
        fresh_transaction_with_category(user.id(), -1000, Some(food_category_id()), 2024, 6, 1);
    let t2 =
        fresh_transaction_with_category(user.id(), -250, Some(food_category_id()), 2024, 6, 15);
    let t3 = fresh_transaction_with_category(
        user.id(),
        -300,
        Some(CategoryId::from_str(TRANSPORT_ID).unwrap()),
        2024,
        6,
        2,
    );
    let t4 = fresh_transaction_with_category(user.id(), -725, None, 2024, 6, 3);
    let t5 =
        fresh_transaction_with_category(user.id(), -500, Some(food_category_id()), 2024, 5, 20);
    for tx in [&t1, &t2, &t3, &t4, &t5] {
        transactions.save(tx).await.expect("save transaction");
    }

    let rows = summary_rows(&pool, user.id()).await;
    assert_eq!(
        rows,
        vec![
            // 2024-05 Food
            ("2024-05".to_string(), Some(FOOD_ID.to_string()), -500, 1),
            // 2024-06: uncategorized (NULL first), Food, Transport
            ("2024-06".to_string(), None, -725, 1),
            ("2024-06".to_string(), Some(FOOD_ID.to_string()), -1250, 2),
            (
                "2024-06".to_string(),
                Some(TRANSPORT_ID.to_string()),
                -300,
                1
            ),
        ],
        "each (user, month, category) gets one aggregated summary row"
    );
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

    let t1 =
        fresh_transaction_with_category(user.id(), -1000, Some(food_category_id()), 2024, 6, 1);
    let t2 =
        fresh_transaction_with_category(user.id(), -250, Some(food_category_id()), 2024, 6, 15);
    transactions.save(&t1).await.expect("save t1");
    transactions.save(&t2).await.expect("save t2");

    transactions
        .delete(user.id(), t1.id())
        .await
        .expect("delete t1");
    let rows = summary_rows(&pool, user.id()).await;
    assert_eq!(
        rows,
        vec![("2024-06".to_string(), Some(FOOD_ID.to_string()), -250, 1)],
        "the summary row is retracted together with the transaction"
    );

    // Deleting the last transaction of a (user, month, category) drops the row.
    transactions
        .delete(user.id(), t2.id())
        .await
        .expect("delete t2");
    assert!(
        summary_rows(&pool, user.id()).await.is_empty(),
        "a summary row with zero transactions must be removed"
    );

    // Deleting an unknown (or foreign) transaction is a NotFound.
    let err = transactions
        .delete(user.id(), TransactionId::new())
        .await
        .expect_err("unknown id must fail");
    assert_eq!(err, RepositoryError::NotFound);
    let other = fresh_user(fresh_email());
    users.save(&other).await.expect("save other user");
    let err = transactions
        .delete(other.id(), t1.id())
        .await
        .expect_err("foreign transaction must fail");
    assert_eq!(err, RepositoryError::NotFound);
}

#[tokio::test]
async fn the_metrics_repository_reads_the_precomputed_summaries() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let users = PgUserRepository::new(pool.clone());
    let transactions = PgTransactionRepository::new(pool.clone());
    let metrics = PgMetricsRepository::new(pool);
    let user = fresh_user(fresh_email());
    users.save(&user).await.expect("save user");

    let salary = CategoryId::from_str(SALARY_ID).unwrap();
    let food = food_category_id();
    let transport = CategoryId::from_str(TRANSPORT_ID).unwrap();
    let income = fresh_transaction_with_category(user.id(), 100_000, Some(salary), 2024, 6, 1);
    let f1 = fresh_transaction_with_category(user.id(), -1000, Some(food), 2024, 6, 2);
    let f2 = fresh_transaction_with_category(user.id(), -250, Some(food), 2024, 6, 3);
    let f_old = fresh_transaction_with_category(user.id(), -500, Some(food), 2024, 5, 20);
    let tr = fresh_transaction_with_category(user.id(), -300, Some(transport), 2024, 6, 4);
    let uncategorized = fresh_transaction_with_category(user.id(), -725, None, 2024, 6, 5);
    for tx in [&income, &f1, &f2, &f_old, &tr, &uncategorized] {
        transactions.save(tx).await.expect("save transaction");
    }

    // spending-by-category for 2024-06: uncategorized excluded, biggest
    // spending (most negative total) first.
    let spending = metrics
        .spending_by_category(user.id(), Month::new(2024, 6).unwrap())
        .await
        .expect("spending_by_category");
    assert_eq!(spending.len(), 3);
    assert_eq!(spending[0].category_id(), food);
    assert_eq!(spending[0].category_name(), "Food");
    assert_eq!(spending[0].total_cents(), -1250);
    assert_eq!(spending[0].transaction_count(), 2);
    assert_eq!(spending[1].category_id(), transport);
    assert_eq!(spending[1].total_cents(), -300);
    assert_eq!(spending[2].category_id(), salary);
    assert_eq!(spending[2].total_cents(), 100_000);

    // Totals for 2024-06 include the uncategorized row.
    let totals = metrics
        .totals_for_month(user.id(), Month::new(2024, 6).unwrap())
        .await
        .expect("totals_for_month");
    assert_eq!(totals.income_cents(), 100_000);
    assert_eq!(totals.expense_cents(), 2275);
    assert_eq!(totals.net_cents(), 97_725);
    assert_eq!(totals.transaction_count(), 5);

    // Category trends: only the months with rows are returned.
    let window = [
        Month::new(2024, 4).unwrap(),
        Month::new(2024, 5).unwrap(),
        Month::new(2024, 6).unwrap(),
    ];
    let trend = metrics
        .category_totals_for_months(user.id(), food, &window)
        .await
        .expect("category_totals_for_months");
    assert_eq!(trend.len(), 2, "only months with rows are returned");
    assert_eq!(trend[0].month(), Month::new(2024, 5).unwrap());
    assert_eq!(trend[0].total_cents(), -500);
    assert_eq!(trend[0].transaction_count(), 1);
    assert_eq!(trend[1].month(), Month::new(2024, 6).unwrap());
    assert_eq!(trend[1].total_cents(), -1250);
    assert_eq!(trend[1].transaction_count(), 2);

    // Another user sees nothing.
    let other = fresh_user(fresh_email());
    users.save(&other).await.expect("save other");
    let other_totals = metrics
        .totals_for_month(other.id(), Month::new(2024, 6).unwrap())
        .await
        .expect("other totals");
    assert_eq!(other_totals.income_cents(), 0);
    assert_eq!(other_totals.expense_cents(), 0);
    assert_eq!(other_totals.transaction_count(), 0);
    assert!(metrics
        .spending_by_category(other.id(), Month::new(2024, 6).unwrap())
        .await
        .expect("other spending")
        .is_empty());
}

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

use chrono::NaiveDate;
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use uuid::Uuid;

use fambank_backend::adapters::postgres::{
    run_migrations, PgTransactionRepository, PgUserRepository,
};
use fambank_backend::domain::transaction::{Category, Money, Note, Transaction, TransactionType};
use fambank_backend::domain::user::{Email, PasswordHash, User, UserId};
use fambank_backend::ports::{RepositoryError, TransactionRepository, UserRepository};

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
    Transaction::create(
        user_id,
        Money::from_cents(cents),
        Category::new("groceries").expect("valid category"),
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

// ------------------------------------------------------- schema guarantees ----

#[tokio::test]
async fn deleting_a_user_cascades_to_their_transactions() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let users = PgUserRepository::new(pool.clone());
    let transactions = PgTransactionRepository::new(pool.clone());
    let user = fresh_user(fresh_email());
    users.save(&user).await.expect("save user");
    let tx = fresh_transaction(user.id(), -100, 2024, 7, 1);
    transactions.save(&tx).await.expect("save transaction");

    // The FK is declared ON DELETE CASCADE: removing the user must succeed
    // and take the transactions with it.
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user.id().as_uuid())
        .execute(&pool)
        .await
        .expect("deleting the owning user must not violate the FK");

    assert!(users
        .find_by_id(user.id())
        .await
        .expect("find by id")
        .is_none());
    let remaining = transactions
        .list_for_user(user.id())
        .await
        .expect("list transactions");
    assert!(
        remaining.is_empty(),
        "transactions must be cascade-deleted with their user"
    );
}

#[tokio::test]
async fn transactions_table_rejects_unknown_type_at_the_db_level() {
    let Some(pool) = test_pool().await else {
        eprintln!("skipping: no Postgres reachable (set DATABASE_URL)");
        return;
    };
    let users = PgUserRepository::new(pool.clone());
    let user = fresh_user(fresh_email());
    users.save(&user).await.expect("save user");

    // Bypass the repository to prove the CHECK constraint itself guards
    // the `type` column.
    let result = sqlx::query(
        "INSERT INTO transactions (id, user_id, amount_cents, category, note, date, type) \
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(Uuid::new_v4())
    .bind(user.id().as_uuid())
    .bind(-100_i64)
    .bind("groceries")
    .bind("note")
    .bind(NaiveDate::from_ymd_opt(2024, 8, 1).unwrap())
    .bind("transfer")
    .execute(&pool)
    .await;

    assert!(
        result.is_err(),
        "the DB CHECK constraint must reject a type other than income/expense"
    );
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

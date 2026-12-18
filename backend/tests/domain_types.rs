//! Tests for the domain core types (user, transaction, JWT claims).

use std::str::FromStr;
use std::time::Duration;

use chrono::NaiveDate;
use fambank_backend::domain::claims::Claims;
use fambank_backend::domain::transaction::{
    Category, Money, Note, Transaction, TransactionError, TransactionId, TransactionType,
};
use fambank_backend::domain::user::{Email, EmailError, PasswordHash, User, UserId};

// ---------------------------------------------------------------- user ----

#[test]
fn user_id_roundtrips_through_string() {
    let id = UserId::new();
    let parsed = UserId::from_str(&id.to_string()).expect("uuid string should parse");
    assert_eq!(id, parsed);
}

#[test]
fn user_id_rejects_invalid_string() {
    assert!(UserId::from_str("not-a-uuid").is_err());
}

#[test]
fn email_trims_and_validates() {
    let email = Email::parse("  Alice@Example.com ").unwrap();
    assert_eq!(email.as_str(), "Alice@Example.com");
    assert_eq!(email.to_string(), "Alice@Example.com");
}

#[test]
fn email_rejects_invalid_addresses() {
    assert!(matches!(Email::parse(""), Err(EmailError::Empty)));
    assert!(matches!(Email::parse("   "), Err(EmailError::Empty)));
    assert!(matches!(
        Email::parse("no-at-sign"),
        Err(EmailError::MissingAt)
    ));
    assert!(matches!(
        Email::parse("@example.com"),
        Err(EmailError::EmptyLocalPart)
    ));
    assert!(matches!(
        Email::parse("alice@"),
        Err(EmailError::EmptyDomain)
    ));
    assert!(matches!(
        Email::parse("alice@example"),
        Err(EmailError::MissingDotInDomain)
    ));
    assert!(matches!(
        Email::parse("ali ce@example.com"),
        Err(EmailError::Whitespace)
    ));
}

#[test]
fn password_hash_rejects_empty_and_never_leaks_in_debug() {
    assert!(PasswordHash::new("").is_err());
    assert!(PasswordHash::new("   ").is_err());

    let hash = PasswordHash::new("$argon2id$v=19$m=65536$t=3$p=4$c2FsdA$aGFzaA").unwrap();
    assert_eq!(
        hash.as_str(),
        "$argon2id$v=19$m=65536$t=3$p=4$c2FsdA$aGFzaA"
    );

    let debug = format!("{hash:?}");
    assert!(debug.contains("redacted"), "debug was: {debug}");
    assert!(
        !debug.contains("argon2id"),
        "debug leaked the hash: {debug}"
    );
}

#[test]
fn user_aggregate_exposes_its_fields() {
    let id = UserId::new();
    let email = Email::parse("bob@example.com").unwrap();
    let hash = PasswordHash::new("hash-value").unwrap();

    let user = User::new(id, email.clone(), hash);

    assert_eq!(user.id(), &id);
    assert_eq!(user.email(), &email);
    assert_eq!(user.password_hash().as_str(), "hash-value");
}

// ---------------------------------------------------------- transaction ----

#[test]
fn transaction_type_roundtrips_through_string() {
    assert_eq!(TransactionType::Income.as_str(), "income");
    assert_eq!(TransactionType::Expense.as_str(), "expense");
    assert_eq!(TransactionType::Income.to_string(), "income");
    assert_eq!(
        TransactionType::from_str("income").unwrap(),
        TransactionType::Income
    );
    assert_eq!(
        TransactionType::from_str("expense").unwrap(),
        TransactionType::Expense
    );
    assert!(TransactionType::from_str("transfer").is_err());
}

#[test]
fn money_displays_exact_decimal_amounts() {
    assert_eq!(Money::from_cents(0).to_string(), "0.00");
    assert_eq!(Money::from_cents(5).to_string(), "0.05");
    assert_eq!(Money::from_cents(-5).to_string(), "-0.05");
    assert_eq!(Money::from_cents(100).to_string(), "1.00");
    assert_eq!(Money::from_cents(12345).to_string(), "123.45");
    assert_eq!(Money::from_cents(-12345).to_string(), "-123.45");
}

#[test]
fn money_cents_roundtrip_and_zero_check() {
    let money = Money::from_cents(-250);
    assert_eq!(money.cents(), -250);
    assert!(!money.is_zero());
    assert!(Money::zero().is_zero());
    assert!(Money::from_cents(0).is_zero());
}

#[test]
fn category_is_non_empty_and_bounded_to_64_chars() {
    assert!(Category::new("").is_err());
    assert!(Category::new("   ").is_err());
    assert!(Category::new("x".repeat(65)).is_err());
    assert!(Category::new("x".repeat(64)).is_ok());
    assert_eq!(Category::new("  Groceries ").unwrap().as_str(), "Groceries");
}

#[test]
fn note_allows_empty_and_is_bounded_to_500_chars() {
    assert!(Note::new("").is_ok());
    assert_eq!(Note::new("").unwrap().as_str(), "");
    assert!(Note::new("n".repeat(500)).is_ok());
    assert!(Note::new("n".repeat(501)).is_err());
}

#[test]
fn transaction_create_rejects_zero_amount() {
    let result = Transaction::create(
        UserId::new(),
        Money::from_cents(0),
        Category::new("Food").unwrap(),
        None,
        NaiveDate::from_ymd_opt(2026, 1, 15).unwrap(),
        TransactionType::Expense,
    );
    assert!(matches!(result, Err(TransactionError::ZeroAmount)));
}

#[test]
fn transaction_create_builds_a_transaction() {
    let user_id = UserId::new();
    let date = NaiveDate::from_ymd_opt(2026, 2, 1).unwrap();

    let tx = Transaction::create(
        user_id,
        Money::from_cents(-1299),
        Category::new("Groceries").unwrap(),
        Some(Note::new("weekly shop").unwrap()),
        date,
        TransactionType::Expense,
    )
    .unwrap();

    assert_eq!(tx.user_id(), &user_id);
    assert_eq!(tx.amount().cents(), -1299);
    assert_eq!(tx.category().as_str(), "Groceries");
    assert_eq!(tx.note().map(Note::as_str), Some("weekly shop"));
    assert_eq!(tx.date(), date);
    assert_eq!(tx.transaction_type(), TransactionType::Expense);
    assert_ne!(
        tx.id(),
        &TransactionId::from_str("00000000-0000-0000-0000-000000000000").unwrap()
    );
}

// --------------------------------------------------------------- claims ----

#[test]
fn claims_for_user_sets_subject_email_and_expiry_window() {
    let user = User::new(
        UserId::new(),
        Email::parse("carol@example.com").unwrap(),
        PasswordHash::new("hash").unwrap(),
    );
    let now = 1_700_000_000_i64;

    let claims = Claims::for_user(&user, now, Duration::from_secs(3600));

    assert_eq!(claims.sub, user.id().to_string());
    assert_eq!(claims.email, "carol@example.com");
    assert_eq!(claims.iat, now);
    assert_eq!(claims.exp, now + 3600);
    assert!(!claims.is_expired(now + 3599));
    assert!(claims.is_expired(now + 3600));
}

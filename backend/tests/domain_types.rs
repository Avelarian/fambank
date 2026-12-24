//! Tests for the domain core types: user, transaction and JWT claims.

use std::str::FromStr;

use chrono::NaiveDate;
use fambank_backend::domain::category::CategoryId;
use fambank_backend::domain::claims::Claims;
use fambank_backend::domain::transaction::{
    Money, Note, NoteError, Transaction, TransactionError, TransactionId, TransactionType,
};
use fambank_backend::domain::user::{
    Email, EmailError, PasswordHash, PasswordHashError, User, UserId,
};

// ---------------------------------------------------------------- user ----

#[test]
fn user_id_roundtrips_through_display_and_from_str() {
    let id = UserId::new();
    let text = id.to_string();
    let parsed = UserId::from_str(&text).expect("a Display-ed UserId must parse back");
    assert_eq!(id, parsed);
}

#[test]
fn user_id_new_generates_unique_ids() {
    assert_ne!(UserId::new(), UserId::new());
}

#[test]
fn user_id_from_str_rejects_garbage() {
    assert!(UserId::from_str("not-a-uuid").is_err());
}

#[test]
fn email_trims_and_accepts_valid_address() {
    let email = Email::new("  parent@example.com  ").expect("valid email");
    assert_eq!(email.as_str(), "parent@example.com");
    assert_eq!(email.to_string(), "parent@example.com");
}

#[test]
fn email_rejects_empty_missing_at_and_too_long() {
    assert_eq!(Email::new("   "), Err(EmailError::Empty));
    assert_eq!(Email::new("no-at-sign"), Err(EmailError::MissingAt));
    let too_long = format!("{}@example.com", "a".repeat(300));
    assert_eq!(Email::new(too_long), Err(EmailError::TooLong));
}

#[test]
fn email_from_str_roundtrip() {
    let email = Email::new("a@b.co").unwrap();
    assert_eq!(Email::from_str(email.as_str()).unwrap(), email);
}

#[test]
fn password_hash_rejects_empty_input() {
    assert_eq!(PasswordHash::new(""), Err(PasswordHashError::Empty));
    assert!(PasswordHash::new("$argon2id$...").is_ok());
}

#[test]
fn password_hash_debug_never_leaks_the_hash() {
    let hash = PasswordHash::new("super-secret-hash-value").unwrap();
    let debug = format!("{hash:?}");
    assert!(!debug.contains("super-secret-hash-value"));
    assert!(debug.contains("REDACTED"));
}

#[test]
fn user_aggregate_exposes_immutable_accessors() {
    let id = UserId::new();
    let email = Email::new("dad@example.com").unwrap();
    let hash = PasswordHash::new("hash").unwrap();
    let user = User::new(id, email.clone(), hash.clone(), 1_700_000_000);
    assert_eq!(user.id(), id);
    assert_eq!(user.email(), &email);
    assert_eq!(user.password_hash(), &hash);
    assert_eq!(user.created_at(), 1_700_000_000);
}

// ---------------------------------------------------------- transaction ----

#[test]
fn transaction_id_roundtrips_through_display_and_from_str() {
    let id = TransactionId::new();
    assert_eq!(TransactionId::from_str(&id.to_string()).unwrap(), id);
    assert!(TransactionId::from_str("nope").is_err());
}

#[test]
fn transaction_type_roundtrips_through_display_and_from_str() {
    for (value, expected) in [
        (TransactionType::Income, "income"),
        (TransactionType::Expense, "expense"),
    ] {
        assert_eq!(value.as_str(), expected);
        assert_eq!(value.to_string(), expected);
        assert_eq!(TransactionType::from_str(expected).unwrap(), value);
    }
    assert!(TransactionType::from_str("transfer").is_err());
}

#[test]
fn money_is_integer_cents_with_exact_display() {
    assert_eq!(Money::from_cents(1234).to_cents(), 1234);
    assert_eq!(Money::from_cents(1234).to_string(), "12.34");
    assert_eq!(Money::from_cents(-1234).to_string(), "-12.34");
    assert_eq!(Money::from_cents(5).to_string(), "0.05");
    assert_eq!(Money::from_cents(0).to_string(), "0.00");
    assert_eq!(Money::from_cents(-5).to_string(), "-0.05");
    assert!(Money::ZERO.is_zero());
    assert!(!Money::from_cents(1).is_zero());
}

#[test]
fn note_is_bounded_to_500_chars_and_may_be_empty() {
    assert!(Note::new("").unwrap().is_empty());
    assert!(Note::new("a".repeat(500)).is_ok());
    assert_eq!(Note::new("a".repeat(501)), Err(NoteError::TooLong));
}

fn sample_category_id() -> CategoryId {
    CategoryId::from_str("00000000-0000-0000-0000-000000000001").expect("valid category id")
}

fn sample_transaction(amount: Money) -> Result<Transaction, TransactionError> {
    Transaction::create(
        UserId::new(),
        amount,
        Some(sample_category_id()),
        Note::new("weekly shop").unwrap(),
        NaiveDate::from_ymd_opt(2024, 1, 15).unwrap(),
        TransactionType::Expense,
    )
}

#[test]
fn transaction_create_builds_a_transaction_with_fresh_id() {
    let tx = sample_transaction(Money::from_cents(-2599)).expect("non-zero amount");
    assert_eq!(tx.amount(), Money::from_cents(-2599));
    assert_eq!(tx.category_id(), Some(sample_category_id()));
    assert_eq!(tx.note().as_str(), "weekly shop");
    assert_eq!(tx.date(), NaiveDate::from_ymd_opt(2024, 1, 15).unwrap());
    assert_eq!(tx.transaction_type(), TransactionType::Expense);
    assert_ne!(tx.id(), TransactionId::new());
}

#[test]
fn transaction_may_be_uncategorized() {
    let tx = Transaction::create(
        UserId::new(),
        Money::from_cents(-100),
        None,
        Note::new("").unwrap(),
        NaiveDate::from_ymd_opt(2024, 2, 1).unwrap(),
        TransactionType::Expense,
    )
    .expect("non-zero amount");
    assert_eq!(tx.category_id(), None);
}

#[test]
fn transaction_reconstitute_keeps_the_stored_category_id() {
    let id = TransactionId::new();
    let category_id = sample_category_id();
    let tx = Transaction::reconstitute(
        id,
        UserId::new(),
        Money::from_cents(500),
        Some(category_id),
        Note::new("").unwrap(),
        NaiveDate::from_ymd_opt(2024, 3, 1).unwrap(),
        TransactionType::Income,
    );
    assert_eq!(tx.id(), id);
    assert_eq!(tx.category_id(), Some(category_id));
}

#[test]
fn transaction_create_rejects_zero_amount() {
    assert_eq!(
        sample_transaction(Money::ZERO).unwrap_err(),
        TransactionError::ZeroAmount
    );
}

// --------------------------------------------------------------- claims ----

#[test]
fn claims_expose_subject_email_and_timestamps() {
    let user_id = UserId::new();
    let email = Email::new("mom@example.com").unwrap();
    let claims = Claims::for_user(user_id, email.clone(), 1_000, 600);
    assert_eq!(claims.sub(), user_id);
    assert_eq!(claims.email(), &email);
    assert_eq!(claims.issued_at(), 1_000);
    assert_eq!(claims.expires_at(), 1_600);
}

#[test]
fn claims_is_expired_compares_against_expiry() {
    let claims = Claims::for_user(UserId::new(), Email::new("a@b.co").unwrap(), 1_000, 600);
    assert!(!claims.is_expired(1_599));
    assert!(claims.is_expired(1_600));
    assert!(claims.is_expired(2_000));
}

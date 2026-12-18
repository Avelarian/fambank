//! Tests for password hashing (`adapters::password::Argon2PasswordHasher`
//! implementing the `ports::PasswordHasher` port).

use fambank_backend::adapters::password::Argon2PasswordHasher;
use fambank_backend::domain::user::PasswordHash;
use fambank_backend::ports::PasswordHasher;

#[test]
fn hash_produces_an_argon2id_phc_string_and_never_the_plain_password() {
    let hasher = Argon2PasswordHasher::new();
    let hash = hasher.hash("s3cret-password").expect("hash must succeed");
    assert!(
        hash.as_str().starts_with("$argon2id$"),
        "expected an argon2id PHC string, got {}",
        hash.as_str()
    );
    assert!(!hash.as_str().contains("s3cret-password"));
}

#[test]
fn hash_uses_a_random_salt_so_identical_passwords_hash_differently() {
    let hasher = Argon2PasswordHasher::new();
    let first = hasher.hash("same-password").unwrap();
    let second = hasher.hash("same-password").unwrap();
    assert_ne!(first, second, "salts must be random");
}

#[test]
fn verify_accepts_the_correct_password() {
    let hasher = Argon2PasswordHasher::new();
    let hash = hasher.hash("correct horse").unwrap();
    assert!(hasher.verify("correct horse", &hash).unwrap());
}

#[test]
fn verify_rejects_a_wrong_password() {
    let hasher = Argon2PasswordHasher::new();
    let hash = hasher.hash("correct horse").unwrap();
    assert!(!hasher.verify("wrong horse", &hash).unwrap());
}

#[test]
fn verify_with_a_corrupt_hash_is_an_error_not_a_panic() {
    let hasher = Argon2PasswordHasher::new();
    let corrupt = PasswordHash::new("$argon2id$not-a-real-hash").unwrap();
    assert!(hasher.verify("whatever", &corrupt).is_err());
}

//! Tests for the JWT auth gateway: HS256 token signing and verification
//! (`adapters::jwt::Hs256TokenIssuer` implementing the `ports::TokenIssuer`
//! port).

use fambank_backend::adapters::jwt::Hs256TokenIssuer;
use fambank_backend::domain::claims::Claims;
use fambank_backend::domain::user::{Email, UserId};
use fambank_backend::ports::{TokenError, TokenIssuer};

fn sample_claims() -> Claims {
    Claims::for_user(
        UserId::new(),
        Email::new("parent@example.com").expect("valid email"),
        1_000,
        600,
    )
}

#[test]
fn issue_then_verify_roundtrips_the_claims() {
    let issuer = Hs256TokenIssuer::new("test-secret");
    let claims = sample_claims();

    let token = issuer.issue(&claims).expect("issue must succeed");
    // A JWT is three base64url segments: header.payload.signature.
    assert_eq!(token.split('.').count(), 3, "token must be a compact JWT");

    let back = issuer.verify(&token, 1_001).expect("verify must succeed");
    assert_eq!(back, claims);
}

#[test]
fn issued_token_header_is_hs256() {
    let issuer = Hs256TokenIssuer::new("test-secret");
    let token = issuer.issue(&sample_claims()).unwrap();
    let header = jsonwebtoken::decode_header(&token).expect("header must decode");
    assert_eq!(header.alg, jsonwebtoken::Algorithm::HS256);
}

#[test]
fn verify_rejects_a_tampered_signature() {
    let issuer = Hs256TokenIssuer::new("test-secret");
    let token = issuer.issue(&sample_claims()).unwrap();
    let mut tampered = token.clone();
    // Flip the last character of the signature segment.
    let last = tampered.pop().unwrap();
    tampered.push(if last == 'a' { 'b' } else { 'a' });

    let err = issuer
        .verify(&tampered, 1_001)
        .expect_err("tampered token must fail");
    assert_eq!(err, TokenError::Invalid);
}

#[test]
fn verify_rejects_a_token_signed_with_a_different_secret() {
    let issuer = Hs256TokenIssuer::new("test-secret");
    let other = Hs256TokenIssuer::new("another-secret");
    let foreign_token = other.issue(&sample_claims()).unwrap();

    let err = issuer
        .verify(&foreign_token, 1_001)
        .expect_err("foreign token must fail");
    assert_eq!(err, TokenError::Invalid);
}

#[test]
fn verify_rejects_a_token_with_a_different_algorithm() {
    let secret = "test-secret";
    let issuer = Hs256TokenIssuer::new(secret);
    // Hand-craft an HS512 token signed with the same secret: the gateway must
    // refuse anything but HS256 (algorithm-confusion attack).
    #[derive(serde::Serialize)]
    struct Wire {
        sub: String,
        email: String,
        iat: u64,
        exp: u64,
    }
    let claims = sample_claims();
    let wire = Wire {
        sub: claims.sub().to_string(),
        email: claims.email().as_str().to_string(),
        iat: claims.issued_at(),
        exp: claims.expires_at(),
    };
    let hs512_token = jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS512),
        &wire,
        &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()),
    )
    .expect("encode HS512");

    let err = issuer
        .verify(&hs512_token, 1_001)
        .expect_err("non-HS256 token must be rejected");
    assert_eq!(err, TokenError::Invalid);
}

#[test]
fn verify_rejects_expired_tokens_but_accepts_unexpired_ones() {
    let issuer = Hs256TokenIssuer::new("test-secret");
    let claims = sample_claims(); // iat=1000, exp=1600
    let token = issuer.issue(&claims).unwrap();

    assert!(issuer.verify(&token, 1_599).is_ok());
    let err = issuer
        .verify(&token, 1_600)
        .expect_err("expired token must fail");
    assert_eq!(err, TokenError::Expired);
    let err = issuer
        .verify(&token, 9_999)
        .expect_err("long-expired token must fail");
    assert_eq!(err, TokenError::Expired);
}

#[test]
fn verify_rejects_garbage_input() {
    let issuer = Hs256TokenIssuer::new("test-secret");
    for garbage in ["", "not-a-token", "a.b", "a.b.c.d", "a.b.c"] {
        assert!(
            issuer.verify(garbage, 1_001).is_err(),
            "garbage {garbage:?} must be rejected"
        );
    }
}

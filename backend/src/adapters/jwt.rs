//! JWT auth gateway adapter: signs and verifies HS256 JWTs with the
//! [`TokenIssuer`] port. Only HS256 is accepted on verification, which blocks
//! algorithm-confusion attacks.

use std::str::FromStr;

use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};

use crate::domain::claims::Claims;
use crate::domain::user::{Email, UserId};
use crate::ports::{TokenError, TokenIssuer};

/// The wire representation of [`Claims`] inside a JWT.
#[derive(Serialize, Deserialize)]
struct WireClaims {
    sub: String,
    email: String,
    iat: u64,
    exp: u64,
}

impl From<&Claims> for WireClaims {
    fn from(claims: &Claims) -> Self {
        Self {
            sub: claims.sub().to_string(),
            email: claims.email().as_str().to_string(),
            iat: claims.issued_at(),
            exp: claims.expires_at(),
        }
    }
}

impl TryFrom<WireClaims> for Claims {
    type Error = TokenError;

    fn try_from(wire: WireClaims) -> Result<Self, Self::Error> {
        let sub = UserId::from_str(&wire.sub).map_err(|_| TokenError::Invalid)?;
        let email = Email::new(&wire.email).map_err(|_| TokenError::Invalid)?;
        Ok(Claims::for_user(sub, email, wire.iat, wire.exp - wire.iat))
    }
}

/// [`TokenIssuer`] backed by HS256-signed JWTs (`jsonwebtoken`).
pub struct Hs256TokenIssuer {
    secret: Vec<u8>,
}

impl Hs256TokenIssuer {
    /// Creates an issuer from the shared HMAC secret.
    pub fn new(secret: impl Into<String>) -> Self {
        Self {
            secret: secret.into().into_bytes(),
        }
    }
}

impl TokenIssuer for Hs256TokenIssuer {
    fn issue(&self, claims: &Claims) -> Result<String, TokenError> {
        let header = Header::new(Algorithm::HS256);
        let wire = WireClaims::from(claims);
        encode(&header, &wire, &EncodingKey::from_secret(&self.secret))
            .map_err(|_| TokenError::Invalid)
    }

    fn verify(&self, token: &str, now: u64) -> Result<Claims, TokenError> {
        // Only HS256 is accepted. Expiry is checked manually against `now`
        // (below) so verification is deterministic and testable.
        let mut validation = Validation::new(Algorithm::HS256);
        validation.validate_exp = false;
        validation.leeway = 0;
        let data =
            decode::<WireClaims>(token, &DecodingKey::from_secret(&self.secret), &validation)
                .map_err(|_| TokenError::Invalid)?;
        let claims = Claims::try_from(data.claims)?;
        if claims.is_expired(now) {
            return Err(TokenError::Expired);
        }
        Ok(claims)
    }
}

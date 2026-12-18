//! JWT claims carried by the tokens issued at login.

use crate::domain::user::{Email, UserId};

/// The claims embedded in a fambank JWT.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claims {
    sub: UserId,
    email: Email,
    iat: u64,
    exp: u64,
}

impl Claims {
    /// Builds claims for a user, issued at `issued_at` (unix seconds) and
    /// valid for `ttl_seconds`.
    pub fn for_user(user_id: UserId, email: Email, issued_at: u64, ttl_seconds: u64) -> Self {
        Self {
            sub: user_id,
            email,
            iat: issued_at,
            exp: issued_at + ttl_seconds,
        }
    }

    /// The subject: the user id.
    pub fn sub(&self) -> UserId {
        self.sub
    }

    /// The user's email address.
    pub fn email(&self) -> &Email {
        &self.email
    }

    /// Issued-at, unix timestamp in seconds.
    pub fn issued_at(&self) -> u64 {
        self.iat
    }

    /// Expiry, unix timestamp in seconds.
    pub fn expires_at(&self) -> u64 {
        self.exp
    }

    /// Whether the token is expired at time `now` (unix seconds).
    pub fn is_expired(&self, now: u64) -> bool {
        now >= self.exp
    }
}

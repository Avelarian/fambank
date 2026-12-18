//! JWT claims domain type.

use std::time::Duration;

use super::user::User;

/// The claims carried by a JWT access token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claims {
    /// Subject: the user id.
    pub sub: String,
    /// The user's email address.
    pub email: String,
    /// Issued-at time, as seconds since the Unix epoch.
    pub iat: i64,
    /// Expiration time, as seconds since the Unix epoch.
    pub exp: i64,
}

impl Claims {
    /// Builds claims for a user, issued at `issued_at` and expiring after `ttl`.
    pub fn for_user(user: &User, issued_at: i64, ttl: Duration) -> Self {
        Self {
            sub: user.id().to_string(),
            email: user.email().to_string(),
            iat: issued_at,
            exp: issued_at + ttl.as_secs() as i64,
        }
    }

    /// Whether the token is expired at time `now` (seconds since Unix epoch).
    pub fn is_expired(&self, now: i64) -> bool {
        now >= self.exp
    }
}

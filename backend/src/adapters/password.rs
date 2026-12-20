//! Password hashing adapter: argon2id via the `argon2` crate, producing PHC
//! strings (`$argon2id$...`). The plain password is never stored or logged.

use argon2::password_hash::rand_core::{OsRng, RngCore};
use argon2::password_hash::{Error as PhcError, PasswordHash as PhcHash, SaltString};
use argon2::{Argon2, PasswordHasher as Argon2Hasher, PasswordVerifier};

use crate::domain::user::PasswordHash;
use crate::ports::{PasswordHasher, PasswordHashingError};

/// Length of the random salt, in bytes.
const SALT_LEN: usize = 16;

/// [`PasswordHasher`] backed by argon2id with random per-password salts.
#[derive(Default)]
pub struct Argon2PasswordHasher;

impl Argon2PasswordHasher {
    /// Creates the hasher with the default (OWASP-recommended) argon2id params.
    pub fn new() -> Self {
        Self
    }
}

impl PasswordHasher for Argon2PasswordHasher {
    fn hash(&self, password: &str) -> Result<PasswordHash, PasswordHashingError> {
        let mut salt = [0u8; SALT_LEN];
        OsRng.fill_bytes(&mut salt);
        let salt = SaltString::encode_b64(&salt)
            .map_err(|e| PasswordHashingError::HashingFailed(e.to_string()))?;
        let phc = Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map_err(|e| PasswordHashingError::HashingFailed(e.to_string()))?;
        PasswordHash::new(phc.to_string())
            .map_err(|e| PasswordHashingError::HashingFailed(e.to_string()))
    }

    fn verify(&self, password: &str, hash: &PasswordHash) -> Result<bool, PasswordHashingError> {
        let parsed = PhcHash::new(hash.as_str())
            .map_err(|e| PasswordHashingError::InvalidHash(e.to_string()))?;
        // The blanket verifier reports every structural problem as a plain
        // password mismatch, so check the PHC structure ourselves first:
        // only well-formed argon2id hashes with salt and output are verifiable.
        if parsed.algorithm.as_str() != "argon2id" || parsed.salt.is_none() || parsed.hash.is_none()
        {
            return Err(PasswordHashingError::InvalidHash(format!(
                "not a well-formed argon2id PHC hash: {}",
                hash.as_str()
            )));
        }
        match Argon2::default().verify_password(password.as_bytes(), &parsed) {
            Ok(()) => Ok(true),
            // A well-formed hash with a non-matching password is simply `false`.
            Err(PhcError::Password) => Ok(false),
            // Anything else means the stored hash itself is broken.
            Err(e) => Err(PasswordHashingError::InvalidHash(e.to_string())),
        }
    }
}

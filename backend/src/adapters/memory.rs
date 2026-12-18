//! In-memory adapter for the [`UserRepository`] port. Used by tests and handy
//! for local demos; not for production persistence.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;

use crate::domain::user::{Email, User, UserId};
use crate::ports::{RepositoryError, UserRepository};

/// [`UserRepository`] storing users in a `HashMap` behind a mutex.
#[derive(Default)]
pub struct InMemoryUserRepository {
    users: Mutex<HashMap<UserId, User>>,
}

impl InMemoryUserRepository {
    /// Creates an empty repository.
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl UserRepository for InMemoryUserRepository {
    async fn save(&self, user: &User) -> Result<(), RepositoryError> {
        let mut users = self.users.lock().expect("users mutex poisoned");
        if users.values().any(|u| u.email() == user.email()) {
            return Err(RepositoryError::DuplicateEmail);
        }
        users.insert(user.id(), user.clone());
        Ok(())
    }

    async fn find_by_id(&self, id: UserId) -> Result<Option<User>, RepositoryError> {
        let users = self.users.lock().expect("users mutex poisoned");
        Ok(users.get(&id).cloned())
    }

    async fn find_by_email(&self, email: &Email) -> Result<Option<User>, RepositoryError> {
        let users = self.users.lock().expect("users mutex poisoned");
        Ok(users.values().find(|u| u.email() == email).cloned())
    }
}

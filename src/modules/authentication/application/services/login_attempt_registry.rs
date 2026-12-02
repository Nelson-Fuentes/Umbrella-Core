use std::collections::HashMap;
use std::sync::{Arc, Weak};

use super::super::super::domain::{entities::LoginAttempt, errors::AuthenticationError};
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct LoginAttemptRegistry(HashMap<Uuid, RegisteredAttempt>);

pub(crate) struct RegisteredAttempt {
    pub(crate) attempt: LoginAttempt,
    pub(crate) polling: Weak<()>,
    pub(crate) authorized_token: Option<String>,
}

const MAX_ATTEMPTS: usize = 32;

impl LoginAttemptRegistry {
    pub(crate) fn insert(
        &mut self,
        now: OffsetDateTime,
        attempt: LoginAttempt,
    ) -> Result<(), AuthenticationError> {
        self.0.retain(|_, entry| entry.attempt.expires_at > now);
        if self.0.len() >= MAX_ATTEMPTS {
            return Err(AuthenticationError::TooManyAttempts);
        }
        self.reinsert(RegisteredAttempt {
            attempt,
            polling: Weak::new(),
            authorized_token: None,
        });
        Ok(())
    }

    pub(crate) fn reinsert(&mut self, entry: RegisteredAttempt) {
        self.0.insert(entry.attempt.id, entry);
    }

    pub(crate) fn get(&mut self, id: Uuid) -> Option<&mut RegisteredAttempt> {
        self.0.get_mut(&id)
    }

    pub(crate) fn take(&mut self, id: Uuid) -> Option<RegisteredAttempt> {
        self.0.remove(&id)
    }
}

impl RegisteredAttempt {
    pub(crate) fn start_poll(&mut self) -> Arc<()> {
        // Dropping the lease releases the poll even if its future is cancelled.
        let lease = Arc::new(());
        self.polling = Arc::downgrade(&lease);
        lease
    }
}

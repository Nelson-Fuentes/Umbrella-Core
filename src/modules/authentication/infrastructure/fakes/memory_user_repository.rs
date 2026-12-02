use std::{collections::HashMap, sync::Mutex};

use super::super::super::domain::{
    entities::{ProviderIdentity, User},
    errors::AuthenticationError,
    repositories::user_repository::UserRepository,
};
use crate::shared_kernel::UserId;

#[derive(Default)]
pub(crate) struct MemoryUserRepository(Mutex<HashMap<UserId, User>>);

impl UserRepository for MemoryUserRepository {
    fn find_by_provider_identity(
        &self,
        identity: &ProviderIdentity,
    ) -> Result<Option<User>, AuthenticationError> {
        Ok(self
            .0
            .lock()
            .map_err(|_| AuthenticationError::Persistence)?
            .values()
            .find(|user| user.identities().contains(identity))
            .cloned())
    }

    fn load(&self, id: UserId) -> Result<Option<User>, AuthenticationError> {
        Ok(self
            .0
            .lock()
            .map_err(|_| AuthenticationError::Persistence)?
            .get(&id)
            .cloned())
    }

    fn save(&self, user: &User) -> Result<(), AuthenticationError> {
        self.0
            .lock()
            .map_err(|_| AuthenticationError::Persistence)?
            .insert(user.id(), user.clone());
        Ok(())
    }
}

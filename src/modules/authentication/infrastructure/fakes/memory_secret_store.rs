use async_trait::async_trait;
use std::{collections::HashMap, sync::Mutex};

use super::super::super::domain::{
    errors::AuthenticationError, ports::secret_store_port::SecretStorePort,
};

#[derive(Default)]
pub(crate) struct MemorySecretStore {
    tokens: Mutex<HashMap<String, String>>,
    fail_writes: bool,
}

impl MemorySecretStore {
    pub(crate) fn new(fail_writes: bool) -> Self {
        Self {
            fail_writes,
            ..Self::default()
        }
    }
}

#[async_trait]
impl SecretStorePort for MemorySecretStore {
    async fn put(&self, key: &str, token: &str) -> Result<(), AuthenticationError> {
        if self.fail_writes {
            return Err(AuthenticationError::SecureStorageUnavailable);
        }
        self.tokens
            .lock()
            .map_err(|_| AuthenticationError::SecureStorageUnavailable)?
            .insert(key.into(), token.into());
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<Option<String>, AuthenticationError> {
        Ok(self
            .tokens
            .lock()
            .map_err(|_| AuthenticationError::SecureStorageUnavailable)?
            .get(key)
            .cloned())
    }

    async fn delete(&self, key: &str) -> Result<(), AuthenticationError> {
        self.tokens
            .lock()
            .map_err(|_| AuthenticationError::SecureStorageUnavailable)?
            .remove(key);
        Ok(())
    }
}

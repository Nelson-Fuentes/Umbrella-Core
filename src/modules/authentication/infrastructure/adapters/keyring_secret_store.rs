use async_trait::async_trait;

use super::super::super::domain::{
    errors::AuthenticationError, ports::secret_store_port::SecretStorePort,
};
use super::super::datasources::keyring_datasource::entry;

pub(crate) struct KeyringSecretStore;

#[async_trait]
impl SecretStorePort for KeyringSecretStore {
    async fn put(&self, key: &str, token: &str) -> Result<(), AuthenticationError> {
        let (key, token) = (key.to_owned(), token.to_owned());
        tokio::task::spawn_blocking(move || {
            entry(&key)?
                .set_password(&token)
                .map_err(|_| AuthenticationError::SecureStorageUnavailable)
        })
        .await
        .map_err(|_| AuthenticationError::SecureStorageUnavailable)?
    }

    async fn get(&self, key: &str) -> Result<Option<String>, AuthenticationError> {
        let key = key.to_owned();
        tokio::task::spawn_blocking(move || match entry(&key)?.get_password() {
            Ok(token) => Ok(Some(token)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(AuthenticationError::SecureStorageUnavailable),
        })
        .await
        .map_err(|_| AuthenticationError::SecureStorageUnavailable)?
    }

    async fn delete(&self, key: &str) -> Result<(), AuthenticationError> {
        let key = key.to_owned();
        tokio::task::spawn_blocking(move || match entry(&key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(AuthenticationError::SecureStorageUnavailable),
        })
        .await
        .map_err(|_| AuthenticationError::SecureStorageUnavailable)?
    }
}

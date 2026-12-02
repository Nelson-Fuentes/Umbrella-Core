use super::super::errors::AuthenticationError;
use async_trait::async_trait;

#[async_trait]
pub(crate) trait SecretStorePort: Send + Sync {
    async fn put(&self, key: &str, token: &str) -> Result<(), AuthenticationError>;
    async fn get(&self, key: &str) -> Result<Option<String>, AuthenticationError>;
    async fn delete(&self, key: &str) -> Result<(), AuthenticationError>;
}

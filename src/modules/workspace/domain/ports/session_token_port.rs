use async_trait::async_trait;

#[async_trait]
pub(crate) trait SessionTokenPort: Send + Sync {
    /// The access token of the active session, if any.
    async fn current_access_token(&self) -> Option<String>;
}

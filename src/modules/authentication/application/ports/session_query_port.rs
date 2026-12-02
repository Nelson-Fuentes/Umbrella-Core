use async_trait::async_trait;

use super::super::dto::SessionView;

#[async_trait]
pub trait SessionQueryPort: Send + Sync {
    async fn current_session(&self) -> Option<SessionView>;

    /// The access token of the active session, if any. Used by other
    /// modules (e.g. `workspace`) that need to call the provider's API
    /// directly on behalf of the signed-in user.
    async fn current_access_token(&self) -> Option<String>;
}

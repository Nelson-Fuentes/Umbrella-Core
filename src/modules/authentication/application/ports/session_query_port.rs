use async_trait::async_trait;

use super::super::dto::SessionView;

#[async_trait]
pub trait SessionQueryPort: Send + Sync {
    async fn current_session(&self) -> Option<SessionView>;
}

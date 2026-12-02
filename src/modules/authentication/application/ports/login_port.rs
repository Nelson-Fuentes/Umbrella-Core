use async_trait::async_trait;

use super::super::dto::{CoreErrorView, LoginChallengeView, PollOutcomeView, ProviderView};

#[async_trait]
pub trait LoginPort: Send + Sync {
    async fn list_providers(&self) -> Vec<ProviderView>;
    async fn begin_login(&self, provider_id: &str) -> Result<LoginChallengeView, CoreErrorView>;
    async fn poll_login(&self, attempt_id: &str) -> Result<PollOutcomeView, CoreErrorView>;
    async fn cancel_login(&self, attempt_id: &str);
}

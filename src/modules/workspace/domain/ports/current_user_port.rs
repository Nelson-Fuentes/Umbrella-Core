use crate::shared_kernel::UserId;
use async_trait::async_trait;

#[async_trait]
pub(crate) trait CurrentUserPort: Send + Sync {
    async fn current_user(&self) -> Option<UserId>;
}

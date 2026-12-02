use super::super::super::domain::ports::current_user_port::CurrentUserPort;
use crate::{authentication::SessionQueryPort, shared_kernel::UserId};
use async_trait::async_trait;
use std::sync::Arc;

pub(crate) struct AuthenticationCurrentUser(pub Arc<dyn SessionQueryPort>);

#[async_trait]
impl CurrentUserPort for AuthenticationCurrentUser {
    async fn current_user(&self) -> Option<UserId> {
        let session = self.0.current_session().await?;
        UserId::new(session.user.id.parse().ok()?).ok()
    }
}

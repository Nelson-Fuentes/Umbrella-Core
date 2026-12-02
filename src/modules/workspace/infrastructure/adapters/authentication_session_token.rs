use async_trait::async_trait;
use std::sync::Arc;

use super::super::super::domain::ports::session_token_port::SessionTokenPort;
use crate::authentication::SessionQueryPort;

pub(crate) struct AuthenticationSessionToken(pub Arc<dyn SessionQueryPort>);

#[async_trait]
impl SessionTokenPort for AuthenticationSessionToken {
    async fn current_access_token(&self) -> Option<String> {
        self.0.current_access_token().await
    }
}

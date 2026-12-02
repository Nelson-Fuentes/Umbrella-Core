use std::sync::Arc;

use async_trait::async_trait;
use tokio::sync::Mutex;

use super::super::domain::{
    ports::secret_store_port::SecretStorePort,
    repositories::{session_repository::SessionRepository, user_repository::UserRepository},
};
use super::services::{
    login_attempt_registry::LoginAttemptRegistry, provider_registry::ProviderRegistry,
};
use super::{
    dto::{CoreErrorView, LoginChallengeView, PollOutcomeView, ProviderView, SessionView},
    ports::{LoginPort, SessionEventSource, SessionEvents, SessionPort, SessionQueryPort},
};
use crate::shared_kernel::Clock;

pub(crate) struct AuthenticationService {
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) providers: ProviderRegistry,
    pub(crate) attempts: Mutex<LoginAttemptRegistry>,
    pub(crate) users: Arc<dyn UserRepository>,
    pub(crate) sessions: Arc<dyn SessionRepository>,
    pub(crate) secrets: Arc<dyn SecretStorePort>,
    pub(crate) events: Arc<dyn SessionEventSource>,
    pub(crate) session_operation: Mutex<()>,
}

#[async_trait]
impl LoginPort for AuthenticationService {
    async fn list_providers(&self) -> Vec<ProviderView> {
        self.list_provider_views()
    }

    async fn begin_login(&self, id: &str) -> Result<LoginChallengeView, CoreErrorView> {
        Ok(self.start_attempt(id).await?)
    }

    async fn poll_login(&self, id: &str) -> Result<PollOutcomeView, CoreErrorView> {
        Ok(self.poll_attempt(id).await?)
    }

    async fn cancel_login(&self, id: &str) {
        self.cancel_attempt(id).await;
    }
}

#[async_trait]
impl SessionPort for AuthenticationService {
    async fn logout(&self) -> Result<(), CoreErrorView> {
        Ok(self.close_session().await?)
    }

    async fn restore_session(&self) -> Option<SessionView> {
        self.read_session(true).await
    }

    fn subscribe_events(&self) -> SessionEvents {
        self.events.subscribe()
    }
}

#[async_trait]
impl SessionQueryPort for AuthenticationService {
    async fn current_session(&self) -> Option<SessionView> {
        self.get_current_session().await
    }

    async fn current_access_token(&self) -> Option<String> {
        let session = self.get_current_session().await?;
        self.secrets.get(&session.session_id).await.ok().flatten()
    }
}

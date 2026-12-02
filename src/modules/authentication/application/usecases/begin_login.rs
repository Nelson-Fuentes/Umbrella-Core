use super::super::super::domain::{entities::LoginAttempt, errors::AuthenticationError};
use super::super::{
    dto::{LoginChallengeView, mappers},
    service::AuthenticationService,
};

impl AuthenticationService {
    pub(crate) async fn start_attempt(
        &self,
        id: &str,
    ) -> Result<LoginChallengeView, AuthenticationError> {
        tracing::debug!("Starting login attempt");
        let provider = self.providers.get(id)?;
        let challenge = provider.begin().await?;
        let now = self.clock.now();
        let attempt = LoginAttempt::new(
            provider.descriptor().id,
            challenge.challenge,
            challenge.poll_interval,
            challenge.reference,
            now,
        );
        let view = mappers::challenge(&attempt);
        self.attempts.lock().await.insert(now, attempt)?;
        tracing::debug!("Login challenge created");
        Ok(view)
    }
}

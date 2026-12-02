use super::super::super::domain::{
    entities::Session,
    enums::Validity,
    errors::AuthenticationError,
    events::session_events::SessionEvent,
    services::session_validity::{apply_validity, has_expired, needs_validation},
};
use super::super::{
    dto::{SessionView, mappers},
    service::AuthenticationService,
};

impl AuthenticationService {
    pub(crate) async fn read_session(&self, restore: bool) -> Option<SessionView> {
        tracing::debug!(restore, "Reading stored session");
        match self.read_stored_session(restore).await {
            Ok(view) => view,
            Err(_) => {
                tracing::warn!("Could not read current session");
                None
            }
        }
    }

    async fn read_stored_session(
        &self,
        restore: bool,
    ) -> Result<Option<SessionView>, AuthenticationError> {
        loop {
            let operation = self.session_operation.lock().await;
            let Some(mut session) = self.sessions.load_current()? else {
                return Ok(None);
            };
            let now = self.clock.now();
            if has_expired(&session, now) {
                self.expire_session(&mut session).await?;
                return Ok(None);
            }

            let Some(mut user) = self.users.load(session.user_id())? else {
                self.expire_session(&mut session).await?;
                return Ok(None);
            };
            if !restore && !needs_validation(&session, now) {
                return mappers::session_view(&session, &user).map(Some);
            }
            let Some(token) = self.secrets.get(&session.id().to_string()).await? else {
                self.expire_session(&mut session).await?;
                return Ok(None);
            };
            let provider = self.providers.get(session.provider_id().as_str())?;
            drop(operation);
            let validity = provider.validate(&token).await;
            let profile = if restore
                && matches!(validity, Ok(Validity::Valid { expires_at }) if expires_at.is_none_or(|deadline| deadline > self.clock.now()))
            {
                Some(provider.fetch_profile(&token).await)
            } else {
                None
            };
            let _operation = self.session_operation.lock().await;
            let Some(current) = self.sessions.load_current()? else {
                return Ok(None);
            };
            if current != session {
                continue;
            }
            let now = self.clock.now();
            if has_expired(&session, now)
                || matches!(profile, Some(Err(AuthenticationError::InvalidToken)))
            {
                self.expire_session(&mut session).await?;
                return Ok(None);
            }
            match validity {
                Ok(validity) => {
                    if !apply_validity(&mut session, validity, now) {
                        self.expire_session(&mut session).await?;
                        return Ok(None);
                    }
                    if let Some(result) = profile {
                        match result {
                            Ok((identity, profile)) => {
                                user.refresh_profile(&identity, profile)?;
                                self.users.save(&user)?;
                            }
                            Err(
                                AuthenticationError::ProviderUnavailable
                                | AuthenticationError::ProviderTransport,
                            ) => {}
                            Err(error) => return Err(error),
                        }
                    }
                    self.sessions.save(&session)?;
                }
                Err(
                    AuthenticationError::ProviderUnavailable
                    | AuthenticationError::ProviderTransport,
                ) => {}
                Err(error) => return Err(error),
            }
            return mappers::session_view(&session, &user).map(Some);
        }
    }

    async fn expire_session(&self, session: &mut Session) -> Result<(), AuthenticationError> {
        session.expire();
        self.remove_session(session, SessionEvent::Expired).await?;
        tracing::debug!("Session expired");
        Ok(())
    }

    pub(crate) async fn remove_session(
        &self,
        session: &Session,
        event: SessionEvent,
    ) -> Result<(), AuthenticationError> {
        self.sessions.delete()?;
        self.events.publish(event);
        self.delete_secret(session).await;
        Ok(())
    }

    pub(crate) async fn delete_secret(&self, session: &Session) {
        if self
            .secrets
            .delete(&session.id().to_string())
            .await
            .is_err()
        {
            tracing::warn!("Could not delete the session secret");
        }
    }
}

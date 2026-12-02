use uuid::Uuid;

use super::super::super::domain::{
    entities::{ProviderIdentity, Session},
    enums::{LoginFailure, PollOutcome, Validity},
    errors::AuthenticationError,
    events::session_events::SessionEvent,
    ports::identity_provider_port::IdentityProviderPort,
    services::account_resolver::resolve_account,
    value_objects::UserProfile,
};
use super::super::{
    dto::{PollOutcomeView, SessionView, mappers},
    service::AuthenticationService,
};
use time::OffsetDateTime;

impl AuthenticationService {
    pub(crate) async fn poll_attempt(
        &self,
        id: &str,
    ) -> Result<PollOutcomeView, AuthenticationError> {
        tracing::trace!("Polling login attempt");
        let id = Uuid::parse_str(id).map_err(|_| AuthenticationError::NotFound)?;
        let (attempt, _poll_lease, authorized_token) = {
            let mut attempts = self.attempts.lock().await;
            let entry = attempts.get(id).ok_or(AuthenticationError::NotFound)?;
            let now = self.clock.now();
            if now >= entry.attempt.expires_at {
                attempts.take(id);
                return Ok(mappers::failed(LoginFailure::Expired));
            }
            if entry.polling.strong_count() != 0 || now < entry.attempt.next_poll_at {
                let remaining = (entry.attempt.next_poll_at - now).as_seconds_f64().ceil() as u32;
                return Ok(PollOutcomeView::Pending {
                    next_poll_in_secs: remaining.max(1),
                });
            }
            (
                entry.attempt.clone(),
                entry.start_poll(),
                entry.authorized_token.clone(),
            )
        };

        let provider = self.providers.get(attempt.provider_id.as_str())?;
        let outcome = match authorized_token {
            Some(token) => Ok(PollOutcome::Authorized { token }),
            None => provider.poll(&attempt).await,
        };
        let authorized_profile = match &outcome {
            Ok(PollOutcome::Authorized { token }) => {
                {
                    let mut attempts = self.attempts.lock().await;
                    if let Some(entry) = attempts.get(id) {
                        entry.authorized_token = Some(token.clone());
                    }
                }
                Some(Self::authorized_profile(provider, token).await)
            }
            _ => None,
        };
        let mut attempts = self.attempts.lock().await;
        let now = self.clock.now();
        let Some(mut entry) = attempts.take(id) else {
            if now >= attempt.expires_at {
                return Ok(mappers::failed(LoginFailure::Expired));
            }
            return Ok(mappers::failed(LoginFailure::Denied));
        };
        if now >= entry.attempt.expires_at {
            return Ok(mappers::failed(LoginFailure::Expired));
        }
        if matches!(
            outcome,
            Ok(PollOutcome::Pending | PollOutcome::SlowDown)
                | Err(AuthenticationError::ProviderTransport)
        ) || matches!(
            authorized_profile,
            Some(Err(AuthenticationError::ProviderTransport))
        ) {
            entry
                .attempt
                .schedule_poll(now, matches!(outcome, Ok(PollOutcome::SlowDown)));
            let next_poll_in_secs = entry.attempt.poll_interval;
            attempts.reinsert(entry);
            return Ok(PollOutcomeView::Pending { next_poll_in_secs });
        }
        Ok(match outcome {
            Ok(PollOutcome::Authorized { token }) => {
                drop(attempts);
                let (identity, profile, expires_at) = match authorized_profile {
                    Some(Ok(profile)) => profile,
                    Some(Err(AuthenticationError::InvalidToken)) => {
                        return Ok(mappers::failed(LoginFailure::Denied));
                    }
                    Some(Err(_)) => return Ok(mappers::failed(LoginFailure::ProviderUnavailable)),
                    None => return Ok(mappers::failed(LoginFailure::ProviderUnavailable)),
                };
                match self
                    .commit_login(identity, profile, expires_at, &token)
                    .await
                {
                    Ok(session) => PollOutcomeView::Authenticated { session },
                    Err(LoginCommitError::Persistence) => {
                        return Err(AuthenticationError::Persistence);
                    }
                    Err(LoginCommitError::Login(failure)) => mappers::failed(failure),
                }
            }
            Ok(PollOutcome::Failed(failure)) => mappers::failed(failure),
            _ => mappers::failed(LoginFailure::ProviderUnavailable),
        })
    }

    async fn authorized_profile(
        provider: &dyn IdentityProviderPort,
        token: &str,
    ) -> Result<(ProviderIdentity, UserProfile, Option<OffsetDateTime>), AuthenticationError> {
        let (identity, profile) = provider.fetch_profile(token).await?;
        let expires_at = match provider.validate(token).await? {
            Validity::Valid { expires_at } => expires_at,
            Validity::Invalid => return Err(AuthenticationError::InvalidToken),
        };
        Ok((identity, profile, expires_at))
    }

    async fn commit_login(
        &self,
        identity: ProviderIdentity,
        profile: UserProfile,
        expires_at: Option<OffsetDateTime>,
        token: &str,
    ) -> Result<SessionView, LoginCommitError> {
        let _operation = self.session_operation.lock().await;
        let now = self.clock.now();
        if expires_at.is_some_and(|expires| expires <= now) {
            return Err(LoginCommitError::Login(LoginFailure::Expired));
        }

        let persistence_failure = |_| LoginCommitError::Persistence;
        let provider = identity.provider_id().clone();
        let user =
            resolve_account(self.users.as_ref(), identity, profile).map_err(persistence_failure)?;
        let session = Session::start(user.id(), provider, now, expires_at);
        let view = mappers::session_view(&session, &user).map_err(persistence_failure)?;
        let mut previous = self.sessions.load_current().map_err(persistence_failure)?;

        let key = session.id().to_string();
        if self.secrets.put(&key, token).await.is_err() {
            self.delete_secret(&session).await;
            return Err(LoginCommitError::Login(
                LoginFailure::SecureStorageUnavailable,
            ));
        }
        if self
            .users
            .save(&user)
            .and_then(|()| self.sessions.save(&session))
            .is_err()
        {
            self.delete_secret(&session).await;
            return Err(LoginCommitError::Persistence);
        }
        if previous.as_mut().is_some_and(Session::close) {
            self.events.publish(SessionEvent::Closed);
        }
        self.events.publish(SessionEvent::Started {
            session,
            user: Box::new(user),
        });
        if let Some(previous) = previous {
            self.delete_secret(&previous).await;
        }
        tracing::debug!("Authenticated session stored");
        Ok(view)
    }
}

enum LoginCommitError {
    Persistence,
    Login(LoginFailure),
}

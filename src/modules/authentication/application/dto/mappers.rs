use time::format_description::well_known::Rfc3339;

use super::super::super::domain::{
    entities::{LoginAttempt, Session, User},
    enums::{ChallengeKind, LoginFailure, ProviderStatus},
    errors::AuthenticationError,
    events::session_events::SessionEvent,
    value_objects::ProviderDescriptor,
};
use super::{
    CoreErrorView, LoginChallengeView, PollOutcomeView, ProviderView, SessionEventView,
    SessionView, UserView,
};

pub(crate) fn provider(descriptor: ProviderDescriptor) -> ProviderView {
    ProviderView {
        id: descriptor.id.as_str().into(),
        display_name: descriptor.display_name,
        status: match descriptor.status {
            ProviderStatus::Enabled => "enabled",
            ProviderStatus::ComingSoon => "coming_soon",
        }
        .into(),
    }
}

pub(crate) fn challenge(attempt: &LoginAttempt) -> LoginChallengeView {
    LoginChallengeView {
        attempt_id: attempt.id.to_string(),
        kind: match attempt.challenge.kind {
            ChallengeKind::DeviceCode => "device_code",
        }
        .into(),
        user_code: attempt.challenge.user_code.clone(),
        verification_uri: attempt.challenge.verification_uri.clone(),
        expires_in_secs: attempt.challenge.expires_in,
        poll_interval_secs: attempt.poll_interval,
    }
}

pub(crate) fn session_view(
    session: &Session,
    user: &User,
) -> Result<SessionView, AuthenticationError> {
    let profile = user.profile();
    Ok(SessionView {
        session_id: session.id().to_string(),
        user: UserView {
            id: user.id().as_uuid().to_string(),
            display_name: profile.display_name.clone(),
            login: profile.login.clone(),
            avatar_url: profile.avatar_url.clone(),
            verified_email: profile
                .verified_email
                .as_ref()
                .map(|email| email.as_str().into()),
            provider_id: session.provider_id().as_str().into(),
        },
        created_at: session
            .created_at()
            .format(&Rfc3339)
            .map_err(|_| AuthenticationError::InvalidData)?,
    })
}

pub(crate) fn event_view(event: SessionEvent) -> Result<SessionEventView, AuthenticationError> {
    Ok(match event {
        SessionEvent::Started { session, user } => SessionEventView::Started {
            session: session_view(&session, &user)?,
        },
        SessionEvent::Expired => SessionEventView::Expired,
        SessionEvent::Closed => SessionEventView::Closed,
    })
}

pub(crate) fn failed(failure: LoginFailure) -> PollOutcomeView {
    let (reason, message) = match failure {
        LoginFailure::Denied => ("denied", "El inicio de sesión no se completó"),
        LoginFailure::Expired => ("expired", "El código expiró"),
        LoginFailure::ProviderUnavailable => {
            ("provider_unavailable", "No pudimos conectar con GitHub")
        }
        LoginFailure::SecureStorageUnavailable => (
            "secure_storage_unavailable",
            "No pudimos guardar la sesión en el almacén seguro",
        ),
    };
    PollOutcomeView::Failed {
        reason: reason.into(),
        message: message.into(),
    }
}

impl From<AuthenticationError> for CoreErrorView {
    fn from(error: AuthenticationError) -> Self {
        let code = match error {
            AuthenticationError::NotFound => "not_found",
            AuthenticationError::ProviderUnavailable | AuthenticationError::ProviderTransport => {
                "provider_unavailable"
            }
            AuthenticationError::MissingGithubClientId => "missing_github_client_id",
            _ => "internal",
        };
        Self {
            code: code.into(),
            message: error.to_string(),
        }
    }
}

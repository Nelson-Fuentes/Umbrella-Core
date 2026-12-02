use async_trait::async_trait;

use super::super::super::domain::{
    entities::{LoginAttempt, ProviderIdentity},
    enums::{ChallengeKind, LoginFailure, PollOutcome, Validity},
    errors::AuthenticationError,
    ports::identity_provider_port::{IdentityProviderPort, ProviderChallenge},
    value_objects::{LoginChallenge, ProviderDescriptor, UserProfile},
};

#[derive(Debug, Default, Clone, Copy)]
pub enum FakeScenario {
    #[default]
    Success,
    Denied,
    Expired,
    ProviderUnavailable,
    SecureStorageUnavailable,
}

pub(crate) struct FakeIdentityProvider(pub(crate) ProviderDescriptor, pub(crate) FakeScenario);

#[async_trait]
impl IdentityProviderPort for FakeIdentityProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        self.0.clone()
    }

    async fn begin(&self) -> Result<ProviderChallenge, AuthenticationError> {
        Ok(ProviderChallenge {
            challenge: LoginChallenge {
                kind: ChallengeKind::DeviceCode,
                user_code: Some("TEST-CODE".into()),
                verification_uri: None,
                expires_in: 300,
            },
            poll_interval: 1,
            reference: String::new(),
        })
    }

    async fn poll(&self, _: &LoginAttempt) -> Result<PollOutcome, AuthenticationError> {
        Ok(match self.1 {
            FakeScenario::Success | FakeScenario::SecureStorageUnavailable => {
                PollOutcome::Authorized {
                    token: "fake-token".into(),
                }
            }
            FakeScenario::Denied => PollOutcome::Failed(LoginFailure::Denied),
            FakeScenario::Expired => PollOutcome::Failed(LoginFailure::Expired),
            FakeScenario::ProviderUnavailable => {
                return Err(AuthenticationError::ProviderUnavailable);
            }
        })
    }

    async fn fetch_profile(
        &self,
        _: &str,
    ) -> Result<(ProviderIdentity, UserProfile), AuthenticationError> {
        Ok((
            ProviderIdentity::new(self.0.id.clone(), "test-user")?,
            UserProfile::new("Usuario de prueba", "usuario-prueba", None, None)?,
        ))
    }

    async fn validate(&self, _: &str) -> Result<Validity, AuthenticationError> {
        Ok(Validity::Valid { expires_at: None })
    }
}

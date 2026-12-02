use async_trait::async_trait;

use super::super::{
    entities::{LoginAttempt, ProviderIdentity},
    enums::{PollOutcome, Validity},
    errors::AuthenticationError,
    value_objects::{LoginChallenge, ProviderDescriptor, UserProfile},
};

pub(crate) struct ProviderChallenge {
    pub(crate) challenge: LoginChallenge,
    pub(crate) poll_interval: u32,
    pub(crate) reference: String,
}

#[async_trait]
pub(crate) trait IdentityProviderPort: Send + Sync {
    fn descriptor(&self) -> ProviderDescriptor;
    async fn begin(&self) -> Result<ProviderChallenge, AuthenticationError>;
    async fn poll(&self, attempt: &LoginAttempt) -> Result<PollOutcome, AuthenticationError>;
    async fn fetch_profile(
        &self,
        token: &str,
    ) -> Result<(ProviderIdentity, UserProfile), AuthenticationError>;
    async fn validate(&self, token: &str) -> Result<Validity, AuthenticationError>;
}

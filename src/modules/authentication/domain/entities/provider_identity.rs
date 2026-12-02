use super::super::errors::AuthenticationError;
use crate::shared_kernel::ProviderId;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct ProviderIdentity {
    provider_id: ProviderId,
    subject: String,
}

impl ProviderIdentity {
    pub(crate) fn new(
        provider_id: ProviderId,
        subject: impl Into<String>,
    ) -> Result<Self, AuthenticationError> {
        let subject = subject.into();
        if subject.trim().is_empty() {
            return Err(AuthenticationError::InvalidData);
        }
        Ok(Self {
            provider_id,
            subject,
        })
    }

    pub(crate) fn provider_id(&self) -> &ProviderId {
        &self.provider_id
    }

    pub(crate) fn subject(&self) -> &str {
        &self.subject
    }
}

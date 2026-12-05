use std::sync::Arc;

use super::super::super::domain::{
    errors::AuthenticationError,
    ports::identity_provider_port::IdentityProviderPort, value_objects::ProviderDescriptor,
};

pub(crate) struct ProviderRegistry {
    enabled: Vec<Arc<dyn IdentityProviderPort>>,
}

impl ProviderRegistry {
    pub(crate) fn new(enabled: Vec<Arc<dyn IdentityProviderPort>>) -> Self {
        Self { enabled }
    }

    pub(crate) fn descriptors(&self) -> impl Iterator<Item = ProviderDescriptor> + '_ {
        self.enabled
            .iter()
            .map(|provider| provider.descriptor())
    }

    pub(crate) fn get(&self, id: &str) -> Result<&dyn IdentityProviderPort, AuthenticationError> {
        self.enabled
            .iter()
            .map(Arc::as_ref)
            .find(|provider| provider.descriptor().id.as_str() == id)
            .ok_or(AuthenticationError::NotFound)
    }
}

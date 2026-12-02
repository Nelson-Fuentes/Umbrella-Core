use std::sync::Arc;

use super::super::super::domain::{
    enums::ProviderStatus, errors::AuthenticationError,
    ports::identity_provider_port::IdentityProviderPort, value_objects::ProviderDescriptor,
};
use crate::shared_kernel::ProviderId;

pub(crate) struct ProviderRegistry {
    enabled: Vec<Arc<dyn IdentityProviderPort>>,
    upcoming: Vec<ProviderDescriptor>,
}

impl ProviderRegistry {
    pub(crate) fn new(
        enabled: Vec<Arc<dyn IdentityProviderPort>>,
    ) -> Result<Self, AuthenticationError> {
        let upcoming = [("google", "Google"), ("password", "Correo y contraseña")]
            .into_iter()
            .map(|(id, name)| {
                Ok(ProviderDescriptor {
                    id: ProviderId::new(id).map_err(|_| AuthenticationError::Initialization)?,
                    display_name: name.into(),
                    status: ProviderStatus::ComingSoon,
                })
            })
            .collect::<Result<_, AuthenticationError>>()?;
        Ok(Self { enabled, upcoming })
    }

    pub(crate) fn descriptors(&self) -> impl Iterator<Item = ProviderDescriptor> + '_ {
        self.enabled
            .iter()
            .map(|provider| provider.descriptor())
            .chain(
                self.upcoming
                    .iter()
                    .filter(|descriptor| self.get(descriptor.id.as_str()).is_err())
                    .cloned(),
            )
    }

    pub(crate) fn get(&self, id: &str) -> Result<&dyn IdentityProviderPort, AuthenticationError> {
        self.enabled
            .iter()
            .map(Arc::as_ref)
            .find(|provider| {
                let descriptor = provider.descriptor();
                descriptor.id.as_str() == id && descriptor.status == ProviderStatus::Enabled
            })
            .ok_or(AuthenticationError::NotFound)
    }
}

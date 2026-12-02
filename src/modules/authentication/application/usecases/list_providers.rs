use super::super::{
    dto::{ProviderView, mappers},
    service::AuthenticationService,
};

impl AuthenticationService {
    pub(crate) fn list_provider_views(&self) -> Vec<ProviderView> {
        tracing::debug!("Listing identity providers");
        self.providers
            .descriptors()
            .map(mappers::provider)
            .collect()
    }
}

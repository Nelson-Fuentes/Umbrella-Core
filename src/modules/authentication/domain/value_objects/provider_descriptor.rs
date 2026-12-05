use crate::shared_kernel::ProviderId;

#[derive(Clone)]
pub(crate) struct ProviderDescriptor {
    pub(crate) id: ProviderId,
    pub(crate) display_name: String,
}

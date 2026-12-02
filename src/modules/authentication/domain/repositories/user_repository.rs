use super::super::{
    entities::{ProviderIdentity, User},
    errors::AuthenticationError,
};
use crate::shared_kernel::UserId;

pub(crate) trait UserRepository: Send + Sync {
    fn find_by_provider_identity(
        &self,
        identity: &ProviderIdentity,
    ) -> Result<Option<User>, AuthenticationError>;
    fn load(&self, id: UserId) -> Result<Option<User>, AuthenticationError>;
    fn save(&self, user: &User) -> Result<(), AuthenticationError>;
}

use crate::shared_kernel::UserId;

use super::super::{
    entities::{ProviderIdentity, User},
    errors::AuthenticationError,
    repositories::user_repository::UserRepository,
    value_objects::UserProfile,
};

pub(crate) fn resolve_account(
    users: &dyn UserRepository,
    identity: ProviderIdentity,
    profile: UserProfile,
) -> Result<User, AuthenticationError> {
    if let Some(mut user) = users.find_by_provider_identity(&identity)? {
        user.refresh_profile(&identity, profile)?;
        return Ok(user);
    }

    let provider = identity.provider_id().clone();
    User::new(UserId::generate(), vec![identity], provider, profile)
}

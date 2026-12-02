use std::collections::HashSet;

use super::{
    super::{errors::AuthenticationError, value_objects::UserProfile},
    ProviderIdentity,
};
use crate::shared_kernel::{ProviderId, UserId};

#[derive(Clone, Debug)]
pub(crate) struct User {
    id: UserId,
    identities: Vec<ProviderIdentity>,
    last_provider: ProviderId,
    profile: UserProfile,
}

impl User {
    pub(crate) fn new(
        id: UserId,
        identities: Vec<ProviderIdentity>,
        last_provider: ProviderId,
        profile: UserProfile,
    ) -> Result<Self, AuthenticationError> {
        if !identities
            .iter()
            .any(|identity| identity.provider_id() == &last_provider)
            || identities.iter().collect::<HashSet<_>>().len() != identities.len()
        {
            return Err(AuthenticationError::InvalidData);
        }
        Ok(Self {
            id,
            identities,
            last_provider,
            profile,
        })
    }

    pub(crate) fn id(&self) -> UserId {
        self.id
    }

    pub(crate) fn identities(&self) -> &[ProviderIdentity] {
        &self.identities
    }

    pub(crate) fn last_provider(&self) -> &ProviderId {
        &self.last_provider
    }

    pub(crate) fn profile(&self) -> &UserProfile {
        &self.profile
    }

    pub(crate) fn refresh_profile(
        &mut self,
        identity: &ProviderIdentity,
        profile: UserProfile,
    ) -> Result<(), AuthenticationError> {
        if !self.identities.contains(identity) {
            return Err(AuthenticationError::InvalidData);
        }
        self.last_provider = identity.provider_id().clone();
        self.profile = profile;
        Ok(())
    }
}

use serde::{Deserialize, Serialize};
use url::Url;
use uuid::Uuid;

use super::super::super::domain::{
    entities::{ProviderIdentity, User},
    errors::AuthenticationError,
    repositories::user_repository::UserRepository,
    value_objects::{UserProfile, VerifiedEmail},
};
use super::super::datasources::json_file_datasource::JsonFileDatasource;
use crate::shared_kernel::{ProviderId, UserId};

pub(crate) struct JsonUserRepository(pub(crate) JsonFileDatasource);

#[derive(Deserialize, Serialize)]
struct StoredUser {
    id: Uuid,
    identities: Vec<(String, String)>,
    last_provider: String,
    display_name: String,
    #[serde(default)]
    login: String,
    avatar_url: Option<String>,
    verified_email: Option<String>,
}

impl StoredUser {
    fn into_user(self) -> Result<User, AuthenticationError> {
        let provider_id = |id| ProviderId::new(id).map_err(|_| AuthenticationError::Persistence);
        let identities = self
            .identities
            .into_iter()
            .map(|(id, subject)| ProviderIdentity::new(provider_id(id)?, subject))
            .collect::<Result<Vec<_>, _>>()?;
        let avatar_url = self
            .avatar_url
            .as_deref()
            .map(Url::parse)
            .transpose()
            .map_err(|_| AuthenticationError::Persistence)?
            .map(Into::into);
        let email = self
            .verified_email
            .as_deref()
            .map(VerifiedEmail::new)
            .transpose()?;
        User::new(
            UserId::new(self.id).map_err(|_| AuthenticationError::Persistence)?,
            identities,
            provider_id(self.last_provider)?,
            UserProfile::new(self.display_name, self.login, avatar_url, email)?,
        )
    }
}

impl JsonUserRepository {
    fn all(&self) -> Result<Vec<StoredUser>, AuthenticationError> {
        Ok(self.0.load()?.unwrap_or_default())
    }
}

impl UserRepository for JsonUserRepository {
    fn find_by_provider_identity(
        &self,
        identity: &ProviderIdentity,
    ) -> Result<Option<User>, AuthenticationError> {
        self.all()?
            .into_iter()
            .find(|user| {
                user.identities.iter().any(|(id, subject)| {
                    id == identity.provider_id().as_str() && subject == identity.subject()
                })
            })
            .map(StoredUser::into_user)
            .transpose()
    }

    fn load(&self, id: UserId) -> Result<Option<User>, AuthenticationError> {
        self.all()?
            .into_iter()
            .find(|user| user.id == id.as_uuid())
            .map(StoredUser::into_user)
            .transpose()
    }

    fn save(&self, user: &User) -> Result<(), AuthenticationError> {
        let mut users = self.all()?;
        let id = user.id().as_uuid();
        users.retain(|stored| stored.id != id);
        let profile = user.profile();
        users.push(StoredUser {
            id,
            identities: user
                .identities()
                .iter()
                .map(|identity| {
                    (
                        identity.provider_id().as_str().into(),
                        identity.subject().into(),
                    )
                })
                .collect(),
            last_provider: user.last_provider().as_str().into(),
            display_name: profile.display_name.clone(),
            login: profile.login.clone(),
            avatar_url: profile.avatar_url.clone(),
            verified_email: profile
                .verified_email
                .as_ref()
                .map(|email| email.as_str().into()),
        });
        self.0.save(&users)
    }
}

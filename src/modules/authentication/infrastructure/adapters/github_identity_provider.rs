use async_trait::async_trait;
use std::time::Duration;

use super::super::super::domain::{
    entities::{LoginAttempt, ProviderIdentity},
    enums::{LoginFailure, PollOutcome, ProviderStatus, Validity},
    errors::AuthenticationError,
    ports::identity_provider_port::{IdentityProviderPort, ProviderChallenge},
    value_objects::{ProviderDescriptor, UserProfile},
};
use super::super::{
    config::github_config::GithubConfig,
    datasources::github::{
        github_api_datasource::GithubApiDatasource, github_oauth_datasource::GithubOauthDatasource,
    },
    mappers::github_mapper,
};
use crate::shared_kernel::ProviderId;

pub(crate) struct GithubIdentityProvider {
    descriptor: ProviderDescriptor,
    oauth: GithubOauthDatasource,
    api: GithubApiDatasource,
}

impl GithubIdentityProvider {
    pub(crate) fn new(config: GithubConfig) -> Result<Self, AuthenticationError> {
        let client = reqwest::Client::builder()
            .user_agent("umbrella-core")
            .timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| AuthenticationError::Initialization)?;
        Self::with_client(config, client)
    }

    pub(crate) fn with_client(
        config: GithubConfig,
        client: reqwest::Client,
    ) -> Result<Self, AuthenticationError> {
        Ok(Self {
            descriptor: github_descriptor()?,
            oauth: GithubOauthDatasource::new(client.clone(), config.oauth_base, config.client_id),
            api: GithubApiDatasource::new(client, config.api_base),
        })
    }
}

pub(crate) fn github_descriptor() -> Result<ProviderDescriptor, AuthenticationError> {
    Ok(ProviderDescriptor {
        id: ProviderId::new("github").map_err(|_| AuthenticationError::Initialization)?,
        display_name: "GitHub".into(),
        status: ProviderStatus::Enabled,
    })
}

#[async_trait]
impl IdentityProviderPort for GithubIdentityProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        self.descriptor.clone()
    }

    async fn begin(&self) -> Result<ProviderChallenge, AuthenticationError> {
        github_mapper::challenge(self.oauth.begin().await?)
    }

    async fn poll(&self, attempt: &LoginAttempt) -> Result<PollOutcome, AuthenticationError> {
        let response = self.oauth.poll(&attempt.provider_reference).await?;
        Ok(match response.error.as_deref() {
            Some("authorization_pending") => PollOutcome::Pending,
            Some("slow_down") => PollOutcome::SlowDown,
            Some("access_denied") => PollOutcome::Failed(LoginFailure::Denied),
            Some("expired_token") => PollOutcome::Failed(LoginFailure::Expired),
            None => {
                let token = response
                    .access_token
                    .filter(|token| !token.is_empty())
                    .ok_or(AuthenticationError::ProviderUnavailable)?;
                PollOutcome::Authorized { token }
            }
            Some(_) => return Err(AuthenticationError::ProviderUnavailable),
        })
    }

    async fn fetch_profile(
        &self,
        token: &str,
    ) -> Result<(ProviderIdentity, UserProfile), AuthenticationError> {
        github_mapper::profile(self.api.user(token).await?, self.api.emails(token).await?)
    }

    async fn validate(&self, token: &str) -> Result<Validity, AuthenticationError> {
        Ok(if self.api.valid(token).await? {
            Validity::Valid { expires_at: None }
        } else {
            Validity::Invalid
        })
    }
}

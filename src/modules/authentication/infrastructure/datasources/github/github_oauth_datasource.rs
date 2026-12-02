use reqwest::Client;
use serde::de::DeserializeOwned;

use super::super::super::super::domain::errors::AuthenticationError;
use super::super::super::config::github_config::GithubConfig;
use super::models::{DeviceCode, TokenResponse};

pub(crate) struct GithubOauthDatasource {
    client: Client,
    base: String,
    client_id: String,
}

impl GithubOauthDatasource {
    pub(crate) fn new(client: Client, base: String, client_id: String) -> Self {
        Self {
            client,
            base,
            client_id,
        }
    }

    pub(crate) async fn begin(&self) -> Result<DeviceCode, AuthenticationError> {
        if self.client_id.trim().is_empty() {
            return Err(AuthenticationError::MissingGithubClientId);
        }
        self.post(
            "/login/device/code",
            &[
                ("client_id", &self.client_id),
                ("scope", GithubConfig::SCOPE),
            ],
        )
        .await
    }

    pub(crate) async fn poll(
        &self,
        device_code: &str,
    ) -> Result<TokenResponse, AuthenticationError> {
        self.post(
            "/login/oauth/access_token",
            &[
                ("client_id", &self.client_id),
                ("device_code", device_code),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ],
        )
        .await
    }

    async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        form: &[(&str, &str)],
    ) -> Result<T, AuthenticationError> {
        self.client
            .post(format!("{}{path}", self.base.trim_end_matches('/')))
            .header(reqwest::header::ACCEPT, "application/json")
            .form(form)
            .send()
            .await
            .map_err(super::transport_error)?
            .error_for_status()
            .map_err(|_| AuthenticationError::ProviderUnavailable)?
            .json()
            .await
            .map_err(super::transport_error)
    }
}

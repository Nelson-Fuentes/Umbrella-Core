use reqwest::{Client, Response, StatusCode};

use super::super::super::super::domain::errors::AuthenticationError;
use super::models::{GithubEmail, GithubUser};

pub(crate) struct GithubApiDatasource {
    client: Client,
    base: String,
}

impl GithubApiDatasource {
    pub(crate) fn new(client: Client, base: String) -> Self {
        Self { client, base }
    }

    pub(crate) async fn user(&self, token: &str) -> Result<GithubUser, AuthenticationError> {
        Self::decode(self.get("/user", token).await?).await
    }

    pub(crate) async fn emails(
        &self,
        token: &str,
    ) -> Result<Vec<GithubEmail>, AuthenticationError> {
        let response = self.get("/user/emails", token).await?;
        if response.status().is_server_error()
            || matches!(
                response.status(),
                StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
            )
        {
            return Ok(Vec::new());
        }
        if response.status() == StatusCode::OK {
            return Ok(response.json().await.unwrap_or_default());
        }
        Self::decode(response).await
    }

    pub(crate) async fn valid(&self, token: &str) -> Result<bool, AuthenticationError> {
        match self.get("/user", token).await?.status() {
            StatusCode::OK => Ok(true),
            StatusCode::UNAUTHORIZED => Ok(false),
            _ => Err(AuthenticationError::ProviderUnavailable),
        }
    }

    async fn decode<T: serde::de::DeserializeOwned>(
        response: Response,
    ) -> Result<T, AuthenticationError> {
        match response.status() {
            StatusCode::OK => response
                .json()
                .await
                .map_err(super::transport_error),
            StatusCode::UNAUTHORIZED => Err(AuthenticationError::InvalidToken),
            _ => Err(AuthenticationError::ProviderUnavailable),
        }
    }

    async fn get(&self, path: &str, token: &str) -> Result<Response, AuthenticationError> {
        self.client
            .get(format!("{}{path}", self.base.trim_end_matches('/')))
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .bearer_auth(token)
            .send()
            .await
            .map_err(super::transport_error)
    }
}

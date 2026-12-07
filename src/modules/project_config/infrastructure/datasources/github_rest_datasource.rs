use std::{sync::Arc, time::Duration};

use reqwest::{Client, Method, RequestBuilder, Response, Url, header};
use serde::de::DeserializeOwned;

use crate::{authentication::SessionQueryPort, project_config::ProjectConfigError};

pub struct GithubRestDatasource {
    client: Client,
    base: Url,
    session: Arc<dyn SessionQueryPort>,
}

impl GithubRestDatasource {
    pub fn new(base: Url, session: Arc<dyn SessionQueryPort>) -> Self {
        Self {
            client: Client::new(),
            base,
            session,
        }
    }

    pub async fn token(&self) -> Result<String, ProjectConfigError> {
        self.session
            .current_access_token()
            .await
            .ok_or(ProjectConfigError::NotAuthenticated)
    }

    pub fn request(
        &self,
        token: &str,
        method: Method,
        path: &[&str],
    ) -> Result<RequestBuilder, ProjectConfigError> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|_| ProjectConfigError::RemoteUnavailable)?
            .pop_if_empty()
            .extend(path);
        Ok(self
            .client
            .request(method, url)
            .timeout(Duration::from_secs(30))
            .header(header::USER_AGENT, "Umbrella-Core")
            .header(header::ACCEPT, "application/vnd.github+json")
            .bearer_auth(token))
    }

    pub async fn send(request: RequestBuilder) -> Result<Response, ProjectConfigError> {
        request
            .send()
            .await
            .map_err(|_| ProjectConfigError::RemoteUnavailable)
    }

    pub async fn json<T: DeserializeOwned>(response: Response) -> Result<T, ProjectConfigError> {
        Self::check(&response)?;
        response
            .json()
            .await
            .map_err(|_| ProjectConfigError::RemoteUnavailable)
    }

    pub fn check(response: &Response) -> Result<(), ProjectConfigError> {
        if response.status().is_success() {
            Ok(())
        } else {
            Err(ProjectConfigError::RemoteStatus(response.status().as_u16()))
        }
    }
}

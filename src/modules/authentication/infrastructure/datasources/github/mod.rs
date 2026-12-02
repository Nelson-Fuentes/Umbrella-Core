pub(crate) mod github_api_datasource;
pub(crate) mod github_oauth_datasource;
pub(crate) mod models;

use super::super::super::domain::errors::AuthenticationError;

fn transport_error(error: reqwest::Error) -> AuthenticationError {
    if error.is_timeout() || error.is_connect() || error.is_request() || error.is_body() {
        AuthenticationError::ProviderTransport
    } else {
        AuthenticationError::ProviderUnavailable
    }
}

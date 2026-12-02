use super::super::super::domain::errors::AuthenticationError;

pub(crate) fn entry(key: &str) -> Result<keyring::Entry, AuthenticationError> {
    keyring::Entry::new("umbrella", &format!("umbrella/{key}"))
        .map_err(|_| AuthenticationError::SecureStorageUnavailable)
}

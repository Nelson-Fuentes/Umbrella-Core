use super::super::errors::AuthenticationError;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct VerifiedEmail(String);

impl VerifiedEmail {
    pub(crate) fn new(value: &str) -> Result<Self, AuthenticationError> {
        let normalized = value.trim().to_lowercase();
        let Some((local, host)) = normalized.split_once('@') else {
            return Err(AuthenticationError::InvalidData);
        };
        if local.is_empty()
            || host.is_empty()
            || host.contains('@')
            || normalized
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
            || !host.split('.').all(|label| {
                !label.is_empty()
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label.chars().all(|c| c.is_alphanumeric() || c == '-')
            })
        {
            return Err(AuthenticationError::InvalidData);
        }
        Ok(Self(normalized))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

use super::{super::errors::AuthenticationError, VerifiedEmail};

#[derive(Clone, Debug)]
pub(crate) struct UserProfile {
    pub(crate) display_name: String,
    pub(crate) login: String,
    pub(crate) avatar_url: Option<String>,
    pub(crate) verified_email: Option<VerifiedEmail>,
}

impl UserProfile {
    pub(crate) fn new(
        display_name: impl Into<String>,
        login: impl Into<String>,
        avatar_url: Option<String>,
        verified_email: Option<VerifiedEmail>,
    ) -> Result<Self, AuthenticationError> {
        let display_name = display_name.into();
        if display_name.trim().is_empty() {
            return Err(AuthenticationError::InvalidData);
        }
        Ok(Self {
            display_name,
            login: login.into(),
            avatar_url,
            verified_email,
        })
    }
}

use url::Url;

use super::super::super::domain::{
    entities::ProviderIdentity,
    enums::ChallengeKind,
    errors::AuthenticationError,
    ports::identity_provider_port::ProviderChallenge,
    value_objects::{LoginChallenge, UserProfile, VerifiedEmail},
};
use super::super::datasources::github::models::{DeviceCode, GithubEmail, GithubUser};
use crate::shared_kernel::ProviderId;

pub(crate) fn challenge(model: DeviceCode) -> Result<ProviderChallenge, AuthenticationError> {
    let verification_uri = Url::parse(&model.verification_uri)
        .ok()
        .filter(|uri| uri.scheme() == "https" && uri.host_str().is_some())
        .ok_or(AuthenticationError::ProviderUnavailable)?;
    if model.user_code.trim().is_empty()
        || model.device_code.trim().is_empty()
        || model.expires_in == 0
    {
        return Err(AuthenticationError::ProviderUnavailable);
    }
    Ok(ProviderChallenge {
        challenge: LoginChallenge {
            kind: ChallengeKind::DeviceCode,
            user_code: Some(model.user_code),
            verification_uri: Some(verification_uri.into()),
            expires_in: model.expires_in,
        },
        poll_interval: model.interval,
        reference: model.device_code,
    })
}

pub(crate) fn profile(
    user: GithubUser,
    emails: Vec<GithubEmail>,
) -> Result<(ProviderIdentity, UserProfile), AuthenticationError> {
    let provider = ProviderId::new("github").map_err(|_| AuthenticationError::Initialization)?;
    let identity = ProviderIdentity::new(provider, user.id.to_string())?;
    let login = user.login;
    let display_name = user
        .name
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| login.clone());
    let avatar = user
        .avatar_url
        .and_then(|value| Url::parse(&value).ok())
        .filter(|url| matches!(url.scheme(), "http" | "https"))
        .map(Into::into);
    let email = emails
        .into_iter()
        .find(|item| item.primary && item.verified)
        .and_then(|item| VerifiedEmail::new(&item.email).ok());
    Ok((identity, UserProfile::new(display_name, login, avatar, email)?))
}

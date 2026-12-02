#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LoginFailure {
    Denied,
    Expired,
    ProviderUnavailable,
    SecureStorageUnavailable,
}

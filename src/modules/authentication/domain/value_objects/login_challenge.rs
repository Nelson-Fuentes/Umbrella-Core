use super::super::enums::ChallengeKind;

#[derive(Clone)]
pub(crate) struct LoginChallenge {
    pub(crate) kind: ChallengeKind,
    pub(crate) user_code: Option<String>,
    pub(crate) verification_uri: Option<String>,
    pub(crate) expires_in: u32,
}

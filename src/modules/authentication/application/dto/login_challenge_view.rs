#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoginChallengeView {
    pub attempt_id: String,
    pub kind: String,
    pub user_code: Option<String>,
    pub verification_uri: Option<String>,
    pub expires_in_secs: u32,
    pub poll_interval_secs: u32,
}

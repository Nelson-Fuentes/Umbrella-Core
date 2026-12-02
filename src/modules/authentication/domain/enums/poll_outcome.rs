use super::LoginFailure;

pub(crate) enum PollOutcome {
    Pending,
    SlowDown,
    Authorized { token: String },
    Failed(LoginFailure),
}

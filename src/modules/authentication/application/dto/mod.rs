mod login_challenge_view;
mod poll_outcome_view;
mod provider_view;
mod session_view;
mod user_view;

pub(crate) mod mappers;

pub use login_challenge_view::LoginChallengeView;
pub use poll_outcome_view::PollOutcomeView;
pub use provider_view::ProviderView;
pub use session_view::{SessionEventView, SessionView};
pub use user_view::UserView;

#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct CoreErrorView {
    pub code: String,
    pub message: String,
}

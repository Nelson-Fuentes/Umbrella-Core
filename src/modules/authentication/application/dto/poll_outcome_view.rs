use super::SessionView;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PollOutcomeView {
    Pending { next_poll_in_secs: u32 },
    Authenticated { session: SessionView },
    Failed { reason: String, message: String },
}

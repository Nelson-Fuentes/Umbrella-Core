use super::UserView;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SessionView {
    pub session_id: String,
    pub user: UserView,
    pub created_at: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SessionEventView {
    Started { session: SessionView },
    Expired,
    Closed,
}

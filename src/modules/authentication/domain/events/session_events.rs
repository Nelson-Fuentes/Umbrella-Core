use super::super::entities::{Session, User};

#[derive(Clone)]
pub(crate) enum SessionEvent {
    Started { session: Session, user: Box<User> },
    Expired,
    Closed,
}

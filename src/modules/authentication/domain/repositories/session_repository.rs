use super::super::{entities::Session, errors::AuthenticationError};

pub(crate) trait SessionRepository: Send + Sync {
    fn load_current(&self) -> Result<Option<Session>, AuthenticationError>;
    fn save(&self, session: &Session) -> Result<(), AuthenticationError>;
    fn delete(&self) -> Result<(), AuthenticationError>;
}

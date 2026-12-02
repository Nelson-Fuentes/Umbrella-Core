use std::sync::Mutex;

use super::super::super::domain::{
    entities::Session, errors::AuthenticationError,
    repositories::session_repository::SessionRepository,
};

#[derive(Default)]
pub(crate) struct MemorySessionRepository(Mutex<Option<Session>>);

impl SessionRepository for MemorySessionRepository {
    fn load_current(&self) -> Result<Option<Session>, AuthenticationError> {
        Ok(self
            .0
            .lock()
            .map_err(|_| AuthenticationError::Persistence)?
            .clone())
    }

    fn save(&self, session: &Session) -> Result<(), AuthenticationError> {
        *self
            .0
            .lock()
            .map_err(|_| AuthenticationError::Persistence)? = Some(session.clone());
        Ok(())
    }

    fn delete(&self) -> Result<(), AuthenticationError> {
        *self
            .0
            .lock()
            .map_err(|_| AuthenticationError::Persistence)? = None;
        Ok(())
    }
}

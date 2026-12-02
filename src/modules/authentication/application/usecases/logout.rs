use super::super::super::domain::{
    errors::AuthenticationError, events::session_events::SessionEvent,
};
use super::super::service::AuthenticationService;

impl AuthenticationService {
    pub(crate) async fn close_session(&self) -> Result<(), AuthenticationError> {
        let _operation = self.session_operation.lock().await;
        match self.sessions.load_current() {
            Ok(Some(session)) => self.remove_session(&session, SessionEvent::Closed).await?,
            Ok(None) => {}
            Err(_) => {
                self.sessions.delete()?;
                tracing::warn!("Deleted unreadable session metadata without a secret reference");
                self.events.publish(SessionEvent::Closed);
            }
        }
        Ok(())
    }
}

use super::super::{dto::SessionView, service::AuthenticationService};

impl AuthenticationService {
    pub(crate) async fn get_current_session(&self) -> Option<SessionView> {
        tracing::trace!("Checking current session");
        self.read_session(false).await
    }
}

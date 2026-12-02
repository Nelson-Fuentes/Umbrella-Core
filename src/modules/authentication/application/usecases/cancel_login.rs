use super::super::service::AuthenticationService;
use uuid::Uuid;

impl AuthenticationService {
    pub(crate) async fn cancel_attempt(&self, id: &str) {
        tracing::debug!("Cancelling login attempt");
        if let Ok(id) = Uuid::parse_str(id) {
            self.attempts.lock().await.take(id);
        }
    }
}

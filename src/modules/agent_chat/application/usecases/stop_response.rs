use super::super::{ChatError, ChatService};

impl ChatService {
    pub fn stop_project_response(&self, project: &str, session_id: &str) -> Result<(), ChatError> {
        self.session(project, session_id)?;
        self.stop_response(session_id)
    }
    pub fn stop_response(&self, session_id: &str) -> Result<(), ChatError> {
        if let Some(stop) = self
            .running
            .lock()
            .map_err(|_| ChatError::Storage)?
            .get(session_id)
        {
            stop.send_replace(true);
        }
        Ok(())
    }
}

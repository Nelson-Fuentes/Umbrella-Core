use uuid::Uuid;

use crate::project_config::ActiveSpecsRepository;

use super::super::{ChatRoom, ChatService};

impl ChatService {
    pub async fn prepare_room(&self, project: Option<ActiveSpecsRepository>) -> ChatRoom {
        let path = project.as_ref().and_then(|project| project.path.as_deref());
        let agent_available = match path {
            Some(path) => self.agent.detect(path).await.is_ok(),
            None => false,
        };
        ChatRoom {
            session_id: Uuid::new_v4().to_string(),
            project_id: project.as_ref().map(|project| project.project_id.clone()),
            project_name: project.as_ref().map(|project| project.project_name.clone()),
            repository_path: path.map(|path| path.to_string_lossy().into_owned()),
            agent_available,
        }
    }
}

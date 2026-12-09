use time::OffsetDateTime;

use super::super::{ProjectConfigError, entities::known_umbrella_project::KnownUmbrellaProject};

pub trait KnownProjectsRepository: Send + Sync {
    fn clone_parent(&self) -> Result<Option<String>, ProjectConfigError> {
        Ok(None)
    }

    fn remember_clone_parent(&self, _: &str) -> Result<(), ProjectConfigError> {
        Ok(())
    }

    fn list(&self) -> Result<Vec<KnownUmbrellaProject>, ProjectConfigError>;
    fn remove(&self, id: &str) -> Result<(), ProjectConfigError>;
    fn register_and_activate(
        &self,
        project: KnownUmbrellaProject,
    ) -> Result<KnownUmbrellaProject, ProjectConfigError>;
    fn activate(&self, id: &str, opened_at: OffsetDateTime) -> Result<(), ProjectConfigError>;
    fn register_with_github_project(
        &self,
        project: KnownUmbrellaProject,
        node_id: Option<&str>,
    ) -> Result<KnownUmbrellaProject, ProjectConfigError> {
        if node_id.is_some() {
            return Err(ProjectConfigError::Registry);
        }
        self.register_and_activate(project)
    }

    fn github_project_node_id(&self, _id: &str) -> Result<Option<String>, ProjectConfigError> {
        Ok(None)
    }

    fn set_display_name(&self, _id: &str, _name: &str) -> Result<(), ProjectConfigError> {
        Ok(())
    }
}

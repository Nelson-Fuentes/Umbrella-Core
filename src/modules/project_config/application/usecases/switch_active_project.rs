use super::{
    super::{ProjectConfigService, dto::project_config_views::ProjectConfigView},
    load_project_configuration::view,
};
use crate::project_config::ProjectConfigError;

impl ProjectConfigService {
    pub async fn switch_active_project(
        &self,
        project_id: &str,
    ) -> Result<ProjectConfigView, ProjectConfigError> {
        let mut project = self.known_project(project_id)?;
        let snapshot = self.snapshot(&project).await?;
        project.last_opened_at = self.clock.now();
        self.registry.activate(project_id, project.last_opened_at)?;
        project.is_active = true;
        Ok(view(project, snapshot))
    }
}

use super::super::{ProjectConfigService, dto::project_config_views::KnownProjectsView};
use crate::project_config::ProjectConfigError;

impl ProjectConfigService {
    pub fn list_known_projects(&self) -> Result<KnownProjectsView, ProjectConfigError> {
        let projects = self.registry.list()?;
        Ok(KnownProjectsView {
            active_project_id: projects
                .iter()
                .find(|project| project.is_active)
                .map(|project| project.id.clone()),
            projects: projects.into_iter().map(Into::into).collect(),
        })
    }
}

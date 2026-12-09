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

    pub fn projects_missing_title(&self) -> Result<Vec<(String, String)>, ProjectConfigError> {
        let mut missing = Vec::new();
        for project in self.registry.list()? {
            let needs_title = project
                .display_name
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty();
            if needs_title {
                if let Some(node_id) = self.registry.github_project_node_id(&project.id)? {
                    missing.push((project.id, node_id));
                }
            }
        }
        Ok(missing)
    }

    pub fn projects_with_github_node(&self) -> Result<Vec<(String, String)>, ProjectConfigError> {
        let mut projects = Vec::new();
        for project in self.registry.list()? {
            if let Some(node_id) = self.registry.github_project_node_id(&project.id)? {
                projects.push((project.id, node_id));
            }
        }
        Ok(projects)
    }

    pub fn store_display_name(&self, id: &str, name: &str) -> Result<(), ProjectConfigError> {
        self.registry.set_display_name(id, name)
    }
}

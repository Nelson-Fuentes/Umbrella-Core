use super::super::super::domain::errors::WorkspaceError;
use super::super::dto::{ProjectView, mappers::project_view};
use super::ProjectQueries;
use crate::shared_kernel::ProjectId;

impl ProjectQueries {
    pub(super) async fn preview_project_addition(
        &self,
        umbrella_project_id: &str,
        project_node_id: &str,
    ) -> Result<ProjectView, WorkspaceError> {
        let id = self.project_id_for_addition(project_node_id).await?;
        let preview = self
            .projects
            .preview_add_project(umbrella_project_id, &id)
            .await?;

        project_view(preview)
    }

    pub(super) async fn confirm_project_addition(
        &self,
        umbrella_project_id: &str,
        project_node_id: &str,
    ) -> Result<ProjectView, WorkspaceError> {
        let id = self.project_id_for_addition(project_node_id).await?;
        project_view(self.projects.add_project(umbrella_project_id, &id).await?)
    }

    async fn project_id_for_addition(
        &self,
        project_node_id: &str,
    ) -> Result<ProjectId, WorkspaceError> {
        self.users
            .current_user()
            .await
            .ok_or(WorkspaceError::Unauthenticated)?;
        ProjectId::new(project_node_id).map_err(|_| WorkspaceError::NotFound)
    }
}

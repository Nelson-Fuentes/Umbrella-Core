use super::super::super::domain::errors::WorkspaceError;
use super::super::dto::{ProjectView, mappers::project_view};
use super::ProjectQueries;
use crate::shared_kernel::ProjectId;

impl ProjectQueries {
    pub(super) async fn find_project(
        &self,
        umbrella_project_id: &str,
        project_id: &str,
    ) -> Result<ProjectView, WorkspaceError> {
        self.users
            .current_user()
            .await
            .ok_or(WorkspaceError::Unauthenticated)?;
        let id = ProjectId::new(project_id).map_err(|_| WorkspaceError::NotFound)?;
        project_view(
            self.projects
                .get(umbrella_project_id, &id)
                .await?
                .ok_or(WorkspaceError::NotFound)?,
        )
    }
}

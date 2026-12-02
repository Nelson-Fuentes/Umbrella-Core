use super::super::super::domain::errors::WorkspaceError;
use super::super::dto::{ProjectView, mappers::project_view};
use super::ProjectQueries;

impl ProjectQueries {
    pub(super) async fn create_new_project(
        &self,
        title: &str,
        owner: &str,
    ) -> Result<ProjectView, WorkspaceError> {
        self.users
            .current_user()
            .await
            .ok_or(WorkspaceError::Unauthenticated)?;

        project_view(self.projects.create_project(title, owner).await?)
    }
}

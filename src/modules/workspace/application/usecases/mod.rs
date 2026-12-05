mod add_project;
mod create_project;
mod get_project;
mod list_project_groups;
mod list_projects;
mod remove_project;

use async_trait::async_trait;

use crate::shared_kernel::ProjectId;

use super::{
    super::domain::{
        errors::WorkspaceError,
        ports::current_user_port::CurrentUserPort,
        repositories::project_repository::ProjectRepository,
    },
    dto::{ProjectGroupView, ProjectPageView, ProjectView, WorkspaceErrorView},
    ports::project_query_port::ProjectQueryPort,
};

pub(crate) struct ProjectQueries {
    pub users: Box<dyn CurrentUserPort>,
    pub projects: Box<dyn ProjectRepository>,
}

#[async_trait]
impl ProjectQueryPort for ProjectQueries {
    async fn active_board(
        &self,
        umbrella_project_id: &str,
    ) -> Result<Option<String>, WorkspaceErrorView> {
        self.users
            .current_user()
            .await
            .ok_or(WorkspaceError::Unauthenticated)?;
        Ok(self
            .projects
            .active_board(umbrella_project_id)
            .await
            .map_err(WorkspaceError::from)?
            .map(|id| id.as_str().to_owned()))
    }

    async fn set_active_board(
        &self,
        umbrella_project_id: &str,
        project_node_id: &str,
    ) -> Result<(), WorkspaceErrorView> {
        self.users
            .current_user()
            .await
            .ok_or(WorkspaceError::Unauthenticated)?;
        let id = ProjectId::new(project_node_id).map_err(|_| WorkspaceError::NotFound)?;
        self.projects
            .set_active_board(umbrella_project_id, &id)
            .await
            .map_err(WorkspaceError::from)?;
        Ok(())
    }

    async fn list_project_groups(
        &self,
        umbrella_project_id: &str,
    ) -> Result<Vec<ProjectGroupView>, WorkspaceErrorView> {
        self.list_groups(umbrella_project_id).await
    }

    async fn get_project(
        &self,
        umbrella_project_id: &str,
        project_id: &str,
    ) -> Result<ProjectView, WorkspaceErrorView> {
        self.find_project(umbrella_project_id, project_id)
            .await
            .map_err(Into::into)
    }

    async fn list_projects(
        &self,
        umbrella_project_id: &str,
        group: &str,
        cursor: Option<&str>,
        search_term: Option<&str>,
    ) -> Result<ProjectPageView, WorkspaceErrorView> {
        self.list_project_page(umbrella_project_id, group, cursor, search_term)
            .await
            .map_err(Into::into)
    }

    async fn preview_add_project(
        &self,
        umbrella_project_id: &str,
        project_node_id: &str,
    ) -> Result<ProjectView, WorkspaceErrorView> {
        self.preview_project_addition(umbrella_project_id, project_node_id)
            .await
            .map_err(Into::into)
    }

    async fn add_project(
        &self,
        umbrella_project_id: &str,
        project_node_id: &str,
    ) -> Result<ProjectView, WorkspaceErrorView> {
        self.confirm_project_addition(umbrella_project_id, project_node_id)
            .await
            .map_err(Into::into)
    }

    async fn create_project(
        &self,
        umbrella_project_id: &str,
        title: &str,
        owner: &str,
    ) -> Result<ProjectView, WorkspaceErrorView> {
        self.create_new_project(umbrella_project_id, title, owner)
            .await
            .map_err(Into::into)
    }

    async fn remove_project(
        &self,
        umbrella_project_id: &str,
        project_node_id: &str,
    ) -> Result<ProjectView, WorkspaceErrorView> {
        self.confirm_project_removal(umbrella_project_id, project_node_id)
            .await
            .map_err(Into::into)
    }
}

mod add_project;
mod create_project;
mod get_project;
mod list_project_groups;
mod list_projects;
mod remove_project;

use async_trait::async_trait;

use super::{
    super::domain::{
        ports::current_user_port::CurrentUserPort,
        repositories::project_repository::ProjectRepository,
    },
    dto::{ConfigItemView, ProjectGroupView, ProjectPageView, ProjectView, WorkspaceErrorView},
    ports::project_query_port::ProjectQueryPort,
};

pub(crate) struct ProjectQueries {
    pub users: Box<dyn CurrentUserPort>,
    pub projects: Box<dyn ProjectRepository>,
}

#[async_trait]
impl ProjectQueryPort for ProjectQueries {
    async fn list_project_groups(&self) -> Result<Vec<ProjectGroupView>, WorkspaceErrorView> {
        self.list_groups().await
    }

    async fn get_project(&self, project_id: &str) -> Result<ProjectView, WorkspaceErrorView> {
        self.find_project(project_id).await.map_err(Into::into)
    }

    async fn list_projects(
        &self,
        group: &str,
        cursor: Option<&str>,
        search_term: Option<&str>,
    ) -> Result<ProjectPageView, WorkspaceErrorView> {
        self.list_project_page(group, cursor, search_term)
            .await
            .map_err(Into::into)
    }

    async fn preview_add_project(
        &self,
        project_node_id: &str,
    ) -> Result<(ProjectView, Vec<ConfigItemView>), WorkspaceErrorView> {
        self.preview_project_addition(project_node_id)
            .await
            .map_err(Into::into)
    }

    async fn add_project(
        &self,
        project_node_id: &str,
    ) -> Result<ProjectView, WorkspaceErrorView> {
        self.confirm_project_addition(project_node_id)
            .await
            .map_err(Into::into)
    }

    async fn create_project(
        &self,
        title: &str,
        owner: &str,
    ) -> Result<ProjectView, WorkspaceErrorView> {
        self.create_new_project(title, owner).await.map_err(Into::into)
    }

    async fn remove_project(
        &self,
        project_node_id: &str,
    ) -> Result<ProjectView, WorkspaceErrorView> {
        self.confirm_project_removal(project_node_id)
            .await
            .map_err(Into::into)
    }
}

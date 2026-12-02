mod get_project;
mod list_project_groups;

use async_trait::async_trait;

use super::{
    super::domain::{
        ports::current_user_port::CurrentUserPort,
        repositories::project_repository::ProjectRepository,
    },
    dto::{ProjectGroupView, ProjectView, WorkspaceErrorView},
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
}

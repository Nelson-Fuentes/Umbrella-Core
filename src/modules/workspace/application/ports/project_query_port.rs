use super::super::dto::{
    ProjectGroupView, ProjectPageView, ProjectView, WorkspaceErrorView,
};
use async_trait::async_trait;

#[async_trait]
pub trait ProjectQueryPort: Send + Sync {
    async fn active_board(
        &self,
        umbrella_project_id: &str,
    ) -> Result<Option<String>, WorkspaceErrorView>;

    async fn set_active_board(
        &self,
        umbrella_project_id: &str,
        project_node_id: &str,
    ) -> Result<(), WorkspaceErrorView>;

    async fn list_project_groups(
        &self,
        umbrella_project_id: &str,
    ) -> Result<Vec<ProjectGroupView>, WorkspaceErrorView>;

    async fn get_project(
        &self,
        umbrella_project_id: &str,
        project_id: &str,
    ) -> Result<ProjectView, WorkspaceErrorView>;

    async fn list_projects(
        &self,
        umbrella_project_id: &str,
        group: &str,
        cursor: Option<&str>,
        search_term: Option<&str>,
    ) -> Result<ProjectPageView, WorkspaceErrorView>;

    async fn preview_add_project(
        &self,
        umbrella_project_id: &str,
        project_node_id: &str,
    ) -> Result<ProjectView, WorkspaceErrorView>;

    async fn add_project(
        &self,
        umbrella_project_id: &str,
        project_node_id: &str,
    ) -> Result<ProjectView, WorkspaceErrorView>;

    async fn create_project(
        &self,
        umbrella_project_id: &str,
        title: &str,
        owner: &str,
    ) -> Result<ProjectView, WorkspaceErrorView>;

    async fn remove_project(
        &self,
        umbrella_project_id: &str,
        project_node_id: &str,
    ) -> Result<ProjectView, WorkspaceErrorView>;
}

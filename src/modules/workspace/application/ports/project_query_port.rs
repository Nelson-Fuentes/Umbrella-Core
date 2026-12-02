use super::super::dto::{
    ConfigItemView, ProjectGroupView, ProjectPageView, ProjectView, WorkspaceErrorView,
};
use async_trait::async_trait;

#[async_trait]
pub trait ProjectQueryPort: Send + Sync {
    async fn list_project_groups(&self) -> Result<Vec<ProjectGroupView>, WorkspaceErrorView>;

    async fn get_project(&self, project_id: &str) -> Result<ProjectView, WorkspaceErrorView>;

    async fn list_projects(
        &self,
        group: &str,
        cursor: Option<&str>,
        search_term: Option<&str>,
    ) -> Result<ProjectPageView, WorkspaceErrorView>;

    async fn preview_add_project(
        &self,
        project_node_id: &str,
    ) -> Result<(ProjectView, Vec<ConfigItemView>), WorkspaceErrorView>;

    async fn add_project(
        &self,
        project_node_id: &str,
    ) -> Result<ProjectView, WorkspaceErrorView>;

    async fn create_project(
        &self,
        title: &str,
        owner: &str,
    ) -> Result<ProjectView, WorkspaceErrorView>;

    async fn remove_project(
        &self,
        project_node_id: &str,
    ) -> Result<ProjectView, WorkspaceErrorView>;
}

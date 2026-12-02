use super::super::dto::{ProjectGroupView, ProjectView, WorkspaceErrorView};
use async_trait::async_trait;

#[async_trait]
pub trait ProjectQueryPort: Send + Sync {
    async fn list_project_groups(&self) -> Result<Vec<ProjectGroupView>, WorkspaceErrorView>;
    async fn get_project(&self, project_id: &str) -> Result<ProjectView, WorkspaceErrorView>;
}

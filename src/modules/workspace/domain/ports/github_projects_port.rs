use async_trait::async_trait;

use super::super::{
    entities::project::Project,
    repositories::project_repository::{ProjectFailureKind, ProjectPage},
    value_objects::config_item::UmbrellaProjectConfigItem,
};
use crate::shared_kernel::ProjectId;

pub(crate) struct GithubProject {
    pub project: Project,
    pub can_administer: bool,
}

#[async_trait]
pub(crate) trait GithubProjectsPort: Send + Sync {
    async fn list(
        &self,
        cursor: Option<&str>,
        search_term: Option<&str>,
    ) -> Result<ProjectPage, ProjectFailureKind>;

    async fn resolve(&self, id: &ProjectId) -> Result<Option<GithubProject>, ProjectFailureKind>;

    async fn create(&self, title: &str, owner: &str) -> Result<Project, ProjectFailureKind>;

    async fn read_configuration(
        &self,
        id: &ProjectId,
    ) -> Result<Vec<UmbrellaProjectConfigItem>, ProjectFailureKind>;

    async fn apply_configuration(
        &self,
        id: &ProjectId,
        items: &[UmbrellaProjectConfigItem],
    ) -> Result<(), ProjectFailureKind>;
}

use async_trait::async_trait;

use super::super::{
    ProjectConfigError,
    entities::project_configuration::{ConfigurationSnapshot, ProjectConfiguration},
    enums::RepositoryVisibility,
    value_objects::repository_ref::RepositoryRef,
};

#[async_trait]
pub trait RemoteRepositoryPort: Send + Sync {
    async fn clone_token(&self) -> Result<String, ProjectConfigError> {
        Err(ProjectConfigError::NotAuthenticated)
    }

    async fn list_destination_owners(&self) -> Result<Vec<String>, ProjectConfigError>;
    async fn list_admin(&self) -> Result<Vec<RepositoryRef>, ProjectConfigError>;
    async fn repository(
        &self,
        owner: &str,
        name: &str,
    ) -> Result<RepositoryRef, ProjectConfigError>;
    async fn admin_repository(
        &self,
        owner: &str,
        name: &str,
    ) -> Result<RepositoryRef, ProjectConfigError>;
    async fn create(
        &self,
        owner: &str,
        name: &str,
        visibility: RepositoryVisibility,
        initialize: bool,
    ) -> Result<RepositoryRef, ProjectConfigError>;
    async fn read_configuration(
        &self,
        owner: &str,
        name: &str,
    ) -> Result<ConfigurationSnapshot, ProjectConfigError>;
    async fn is_empty(&self, repository: &RepositoryRef) -> Result<bool, ProjectConfigError>;
    async fn write_configuration(
        &self,
        config: &ProjectConfiguration,
    ) -> Result<(), ProjectConfigError>;
    async fn read_gitmodules(
        &self,
        repository: &RepositoryRef,
    ) -> Result<Option<String>, ProjectConfigError>;
}

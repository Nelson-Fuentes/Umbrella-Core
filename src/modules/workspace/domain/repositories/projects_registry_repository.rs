use async_trait::async_trait;

use super::super::entities::{
    project::Project,
    umbrella_project_record::{RegistryOperation, UmbrellaProjectRecord},
};
use super::project_repository::ProjectFailureKind;
use crate::shared_kernel::ProjectId;

pub(crate) const REGISTRY_PAGE_SIZE: usize = 30;

pub(crate) struct RegistryEntry {
    pub record: UmbrellaProjectRecord,
    pub project: Project,
}

#[async_trait]
pub(crate) trait ProjectsRegistryRepository: Send + Sync {
    async fn has_repository_association(&self, _: &ProjectId) -> Result<bool, ProjectFailureKind> {
        Ok(false)
    }

    async fn associated_projects(
        &self,
        _: &str,
        _: Option<&str>,
    ) -> Result<Vec<ProjectId>, ProjectFailureKind> {
        Ok(Vec::new())
    }

    async fn active_board(&self, scope: &str) -> Result<Option<ProjectId>, ProjectFailureKind>;

    async fn set_active_board(&self, scope: &str, id: &ProjectId) -> Result<(), ProjectFailureKind>;

    async fn find(
        &self,
        umbrella_project_id: &str,
        id: &ProjectId,
    ) -> Result<Option<RegistryEntry>, ProjectFailureKind>;

    /// La lectura y la escritura se realizan en una sola transacción.
    /// Repetir la última operación devuelve la fila vigente.
    async fn apply(
        &self,
        umbrella_project_id: &str,
        id: &ProjectId,
        operation: RegistryOperation,
        project: Option<Project>,
    ) -> Result<RegistryEntry, ProjectFailureKind>;
}

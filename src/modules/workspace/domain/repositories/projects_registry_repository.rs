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

pub(crate) struct RegistryPage {
    pub entries: Vec<RegistryEntry>,
    pub next_cursor: Option<String>,
}

#[async_trait]
pub(crate) trait ProjectsRegistryRepository: Send + Sync {
    async fn find(&self, id: &ProjectId) -> Result<Option<RegistryEntry>, ProjectFailureKind>;

    async fn list_added(&self, cursor: Option<&str>) -> Result<RegistryPage, ProjectFailureKind>;

    /// La lectura y la escritura se realizan en una sola transacción.
    /// Repetir la última operación devuelve la fila vigente.
    async fn apply(
        &self,
        id: &ProjectId,
        operation: RegistryOperation,
        project: Option<Project>,
    ) -> Result<RegistryEntry, ProjectFailureKind>;
}

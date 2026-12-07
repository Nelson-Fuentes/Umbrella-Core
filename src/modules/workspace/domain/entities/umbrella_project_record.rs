use time::OffsetDateTime;

use super::super::enums::project_status::ProjectStatus;
use super::project::Project;
use crate::shared_kernel::ProjectId;

#[derive(Clone, Debug)]
pub(crate) struct UmbrellaProjectRecord {
    pub umbrella_project_id: String,
    pub project_node_id: ProjectId,
    pub added_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub last_operation: RegistryOperation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RegistryOperation {
    Agregar,
    Quitar,
}

impl UmbrellaProjectRecord {
    pub(crate) fn apply_to(&self, mut project: Project) -> Project {
        debug_assert_eq!(project.node_id, self.project_node_id);
        let (status, added_at) = match self.last_operation {
            RegistryOperation::Agregar => (ProjectStatus::Agregado, Some(self.added_at)),
            RegistryOperation::Quitar => (ProjectStatus::PendienteDeAgregar, None),
        };
        project.status = status;
        project.added_at = added_at;
        project
    }
}

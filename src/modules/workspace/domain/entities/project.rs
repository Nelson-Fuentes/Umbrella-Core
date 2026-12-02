use time::OffsetDateTime;

use super::super::enums::project_status::ProjectStatus;
use crate::shared_kernel::ProjectId;

#[derive(Clone)]
pub(crate) struct Project {
    pub id: ProjectId,
    pub name: String,
    pub description: String,
    pub last_activity: OffsetDateTime,
    pub status: ProjectStatus,
}

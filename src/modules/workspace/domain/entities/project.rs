use time::OffsetDateTime;

use super::super::enums::{
    availability::Availability,
    project_status::ProjectStatus,
};
use crate::shared_kernel::ProjectId;

#[derive(Clone, Debug)]
pub(crate) struct Project {
    pub node_id: ProjectId,
    pub title: String,
    pub owner: String,
    pub number: i32,
    pub visibility: ProjectVisibility,
    pub html_url: String,
    pub status: ProjectStatus,
    pub availability: Availability,
    pub added_at: Option<OffsetDateTime>,
    pub description: String,
    pub last_activity: OffsetDateTime,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ProjectVisibility {
    Publico,
    Privado,
}

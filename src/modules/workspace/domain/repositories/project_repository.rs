use super::super::entities::{project::Project, project_group::ProjectGroup};
use crate::shared_kernel::{ProjectId, UserId};

pub(crate) trait ProjectRepository: Send + Sync {
    fn list_groups(&self, user_id: UserId) -> Vec<ProjectGroup>;
    fn get(&self, id: &ProjectId) -> Option<Project>;
}

use super::super::super::domain::{
    entities::{project::Project, project_group::ProjectGroup},
    repositories::project_repository::ProjectRepository,
};
use super::super::datasources::mock_projects_datasource::MockProjectsDatasource;
use crate::shared_kernel::{ProjectId, UserId};

pub(crate) struct MockProjectRepository(pub MockProjectsDatasource);

impl ProjectRepository for MockProjectRepository {
    fn list_groups(&self, _: UserId) -> Vec<ProjectGroup> {
        self.0.0.clone()
    }

    fn get(&self, id: &ProjectId) -> Option<Project> {
        self.0
            .0
            .iter()
            .flat_map(|group| &group.projects)
            .find(|project| &project.id == id)
            .cloned()
    }
}

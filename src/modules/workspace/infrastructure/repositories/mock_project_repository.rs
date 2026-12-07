use async_trait::async_trait;

use super::super::super::domain::{
    entities::{project::Project, project_group::ProjectGroup},
    enums::project_status::ProjectStatus,
    repositories::project_repository::{
        ProjectFailureKind, ProjectPage, ProjectRepository, matches_search,
    },
};
use super::super::datasources::mock_projects_datasource::MockProjectsDatasource;
use crate::shared_kernel::{ProjectId, UserId};

pub(crate) struct MockProjectRepository(pub MockProjectsDatasource);

#[async_trait]
impl ProjectRepository for MockProjectRepository {
    async fn active_board(&self, _: &str) -> Result<Option<ProjectId>, ProjectFailureKind> {
        Ok(None)
    }

    async fn set_active_board(&self, _: &str, _: &ProjectId) -> Result<(), ProjectFailureKind> {
        Err(ProjectFailureKind::NotFound)
    }

    async fn list_groups(
        &self,
        _: &str,
        _: UserId,
    ) -> Result<Vec<ProjectGroup>, ProjectFailureKind> {
        Ok(self.0.0.clone())
    }

    async fn get(&self, _: &str, id: &ProjectId) -> Result<Option<Project>, ProjectFailureKind> {
        Ok(self
            .0
            .0
            .iter()
            .flat_map(|group| &group.projects)
            .find(|project| &project.node_id == id)
            .cloned())
    }

    async fn list_projects(
        &self,
        _: &str,
        status: ProjectStatus,
        cursor: Option<&str>,
        search_term: Option<&str>,
    ) -> Result<ProjectPage, ProjectFailureKind> {
        if cursor.is_some() {
            return Err(ProjectFailureKind::InvalidData);
        }

        Ok(ProjectPage {
            items: self
                .0
                .0
                .iter()
                .flat_map(|group| &group.projects)
                .filter(|project| {
                    project.status == status && matches_search(&project.title, search_term)
                })
                .cloned()
                .collect(),
            next_cursor: None,
            has_more: false,
        })
    }

    async fn preview_add_project(
        &self,
        umbrella_project_id: &str,
        id: &ProjectId,
    ) -> Result<Project, ProjectFailureKind> {
        self.get(umbrella_project_id, id)
            .await?
            .ok_or(ProjectFailureKind::NotFound)
    }

    async fn add_project(&self, _: &str, _: &ProjectId) -> Result<Project, ProjectFailureKind> {
        Err(ProjectFailureKind::InvalidData)
    }

    async fn create_project(
        &self,
        _: &str,
        _: &str,
        _: &str,
    ) -> Result<Project, ProjectFailureKind> {
        Err(ProjectFailureKind::InvalidData)
    }

    async fn remove_project(&self, _: &str, _: &ProjectId) -> Result<Project, ProjectFailureKind> {
        Err(ProjectFailureKind::InvalidData)
    }
}

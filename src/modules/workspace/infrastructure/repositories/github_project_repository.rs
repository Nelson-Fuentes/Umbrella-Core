use async_trait::async_trait;

use super::super::super::domain::{
    entities::{project::Project, project_group::ProjectGroup, umbrella_project_record::RegistryOperation},
    enums::{availability::Availability, project_status::ProjectStatus},
    ports::github_projects_port::GithubProjectsPort,
    repositories::{
        project_repository::{AddProjectPreview, ProjectFailureKind, ProjectPage, ProjectRepository, matches_search},
        projects_registry_repository::{ProjectsRegistryRepository, RegistryEntry},
    },
    value_objects::config_item::UmbrellaProjectConfigItem,
};
use crate::shared_kernel::{ProjectId, UserId};

pub(crate) struct GithubProjectRepository {
    pub github: Box<dyn GithubProjectsPort>,
    pub registry: Box<dyn ProjectsRegistryRepository>,
}

impl GithubProjectRepository {
    async fn registered_project(
        &self,
        entry: RegistryEntry,
    ) -> Result<Option<Project>, ProjectFailureKind> {
        match self.github.resolve(&entry.record.project_node_id).await? {
            Some(remote) if remote.can_administer => {
                Ok(Some(entry.record.apply_to(remote.project)))
            }
            Some(_) => Ok(None),
            None if entry.record.last_operation == RegistryOperation::Agregar => {
                let mut project = entry.project;
                project.availability = Availability::NoDisponible;
                Ok(Some(project))
            }
            None => Ok(None),
        }
    }

    async fn candidate(&self, id: &ProjectId) -> Result<Project, ProjectFailureKind> {
        let remote = self.github.resolve(id).await?.ok_or(ProjectFailureKind::NotFound)?;
        if !remote.can_administer {
            return Err(ProjectFailureKind::SinPermisos);
        }
        Ok(remote.project)
    }

    async fn mark_added(&self, project: Project) -> Result<Project, ProjectFailureKind> {
        let id = project.node_id.clone();
        let entry = self.registry.apply(&id, RegistryOperation::Agregar, Some(project)).await?;
        Ok(entry.project)
    }
}

#[async_trait]
impl ProjectRepository for GithubProjectRepository {
    async fn list_groups(&self, _: UserId) -> Result<Vec<ProjectGroup>, ProjectFailureKind> {
        let mut groups = Vec::new();

        for (status, id, name) in [
            (ProjectStatus::Agregado, "agregado", "Agregados"),
            (
                ProjectStatus::PendienteDeAgregar,
                "pendiente_de_agregar",
                "Pendientes de agregar",
            ),
        ] {
            let mut projects = Vec::new();
            let mut cursor = None;

            loop {
                let page = self.list_projects(status, cursor.as_deref(), None).await?;
                projects.extend(page.items);
                cursor = page.next_cursor;
                if cursor.is_none() {
                    break;
                }
            }

            groups.push(ProjectGroup { id: id.into(), name: name.into(), projects });
        }

        Ok(groups)
    }

    async fn get(&self, id: &ProjectId) -> Result<Option<Project>, ProjectFailureKind> {
        if let Some(entry) = self.registry.find(id).await? {
            return self.registered_project(entry).await;
        }
        Ok(self.github.resolve(id).await?
            .filter(|remote| remote.can_administer)
            .map(|remote| remote.project))
    }

    async fn list_projects(
        &self,
        group: ProjectStatus,
        cursor: Option<&str>,
        search_term: Option<&str>,
    ) -> Result<ProjectPage, ProjectFailureKind> {
        match group {
            ProjectStatus::Agregado => {
                let page = self.registry.list_added(cursor).await?;
                let mut items = Vec::new();

                for entry in page.entries {
                    if let Some(project) = self.registered_project(entry).await? {
                        if matches_search(&project.title, search_term) {
                            items.push(project);
                        }
                    }
                }

                Ok(ProjectPage {
                    items,
                    has_more: page.next_cursor.is_some(),
                    next_cursor: page.next_cursor,
                })
            }
            ProjectStatus::PendienteDeAgregar => {
                let page = self.github.list(cursor, search_term).await?;
                let mut items = Vec::new();

                for project in page.items {
                    let entry = self.registry.find(&project.node_id).await?;
                    if !entry.is_some_and(|entry| entry.record.last_operation == RegistryOperation::Agregar) {
                        items.push(project);
                    }
                }

                Ok(ProjectPage { items, next_cursor: page.next_cursor, has_more: page.has_more })
            }
        }
    }

    async fn preview_add_project(
        &self,
        id: &ProjectId,
    ) -> Result<AddProjectPreview, ProjectFailureKind> {
        let mut project = self.candidate(id).await?;
        if let Some(entry) = self.registry.find(id).await? {
            project = entry.record.apply_to(project);
        }
        let config_items = self.github.read_configuration(id).await?;
        Ok(AddProjectPreview { project, config_items })
    }

    async fn add_project(&self, id: &ProjectId) -> Result<Project, ProjectFailureKind> {
        if let Some(entry) = self.registry.find(id).await? {
            if entry.record.last_operation == RegistryOperation::Agregar {
                return Ok(entry.project);
            }
        }

        let project = self.candidate(id).await?;
        let missing: Vec<_> = self.github.read_configuration(id).await?
            .into_iter()
            .filter(|item| !item.present)
            .collect();
        self.github.apply_configuration(id, &missing).await?;
        self.mark_added(project).await
    }

    async fn create_project(&self, title: &str, owner: &str) -> Result<Project, ProjectFailureKind> {
        let title = title.trim();
        let owner = owner.trim();
        if title.is_empty() || owner.is_empty() {
            return Err(ProjectFailureKind::InvalidData);
        }

        let project = self.github.create(title, owner).await?;
        let configuration = UmbrellaProjectConfigItem::mock_checklist(true);
        self.github.apply_configuration(&project.node_id, &configuration).await?;
        self.mark_added(project).await
    }

    async fn remove_project(&self, id: &ProjectId) -> Result<Project, ProjectFailureKind> {
        let entry = self.registry.apply(id, RegistryOperation::Quitar, None).await?;
        Ok(entry.project)
    }
}

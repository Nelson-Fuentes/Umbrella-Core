use async_trait::async_trait;

use super::super::super::domain::{
    entities::{
        project::Project, project_group::ProjectGroup, umbrella_project_record::RegistryOperation,
    },
    enums::{availability::Availability, project_status::ProjectStatus},
    ports::github_projects_port::GithubProjectsPort,
    repositories::{
        project_repository::{
            ProjectFailureKind, ProjectPage, ProjectRepository, matches_search,
        },
        projects_registry_repository::{ProjectsRegistryRepository, RegistryEntry, REGISTRY_PAGE_SIZE},
    },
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
        let remote = self
            .github
            .resolve(id)
            .await?
            .ok_or(ProjectFailureKind::NotFound)?;
        if !remote.can_administer {
            return Err(ProjectFailureKind::SinPermisos);
        }
        Ok(remote.project)
    }

    async fn mark_added(
        &self,
        umbrella_project_id: &str,
        project: Project,
    ) -> Result<Project, ProjectFailureKind> {
        let id = project.node_id.clone();
        let entry = self
            .registry
            .apply(
                umbrella_project_id,
                &id,
                RegistryOperation::Agregar,
                Some(project),
            )
            .await?;
        Ok(entry.project)
    }
}

#[async_trait]
impl ProjectRepository for GithubProjectRepository {
    async fn active_board(&self, scope: &str) -> Result<Option<ProjectId>, ProjectFailureKind> {
        self.registry.active_board(scope).await
    }

    async fn set_active_board(&self, scope: &str, id: &ProjectId) -> Result<(), ProjectFailureKind> {
        self.registry.set_active_board(scope, id).await
    }

    async fn list_groups(
        &self,
        umbrella_project_id: &str,
        _: UserId,
    ) -> Result<Vec<ProjectGroup>, ProjectFailureKind> {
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
                let page = self
                    .list_projects(umbrella_project_id, status, cursor.as_deref(), None)
                    .await?;
                projects.extend(page.items);
                cursor = page.next_cursor;
                if cursor.is_none() {
                    break;
                }
            }

            groups.push(ProjectGroup {
                id: id.into(),
                name: name.into(),
                projects,
            });
        }

        Ok(groups)
    }

    async fn get(
        &self,
        umbrella_project_id: &str,
        id: &ProjectId,
    ) -> Result<Option<Project>, ProjectFailureKind> {
        if let Some(entry) = self.registry.find(umbrella_project_id, id).await? {
            return self.registered_project(entry).await;
        }
        Ok(self
            .github
            .resolve(id)
            .await?
            .filter(|remote| remote.can_administer)
            .map(|remote| remote.project))
    }

    async fn list_projects(
        &self,
        umbrella_project_id: &str,
        group: ProjectStatus,
        cursor: Option<&str>,
        search_term: Option<&str>,
    ) -> Result<ProjectPage, ProjectFailureKind> {
        match group {
            ProjectStatus::Agregado => {
                let mut ids = self
                    .registry
                    .associated_projects(umbrella_project_id, cursor)
                    .await?;
                let has_more = ids.len() > REGISTRY_PAGE_SIZE;
                ids.truncate(REGISTRY_PAGE_SIZE);
                let next_cursor = ids.last().filter(|_| has_more).map(|id| id.as_str().to_owned());
                let mut items = Vec::new();

                for id in ids {
                    if let Some(remote) = self.github.resolve(&id).await?
                        && remote.can_administer
                        && matches_search(&remote.project.title, search_term)
                    {
                        let mut project = remote.project;
                        project.status = ProjectStatus::Agregado;
                        items.push(project);
                    }
                }

                Ok(ProjectPage {
                    items,
                    has_more,
                    next_cursor,
                })
            }
            ProjectStatus::PendienteDeAgregar => {
                let page = self.github.list(cursor, search_term).await?;
                let mut items = Vec::new();

                for project in page.items {
                    if !self.registry.has_repository_association(&project.node_id).await? {
                        items.push(project);
                    }
                }

                Ok(ProjectPage {
                    items,
                    next_cursor: page.next_cursor,
                    has_more: page.has_more,
                })
            }
        }
    }

    async fn preview_add_project(
        &self,
        _: &str,
        id: &ProjectId,
    ) -> Result<Project, ProjectFailureKind> {
        self.candidate(id).await
    }

    async fn add_project(
        &self,
        umbrella_project_id: &str,
        id: &ProjectId,
    ) -> Result<Project, ProjectFailureKind> {
        if let Some(entry) = self.registry.find(umbrella_project_id, id).await?
            && entry.record.last_operation == RegistryOperation::Agregar
        {
            return Ok(entry.project);
        }

        let project = self.candidate(id).await?;
        self.mark_added(umbrella_project_id, project).await
    }

    async fn create_project(
        &self,
        _: &str,
        title: &str,
        owner: &str,
    ) -> Result<Project, ProjectFailureKind> {
        let title = title.trim();
        let owner = owner.trim();
        if title.is_empty() || owner.is_empty() {
            return Err(ProjectFailureKind::InvalidData);
        }

        self.github.create(title, owner).await
    }

    async fn remove_project(
        &self,
        umbrella_project_id: &str,
        id: &ProjectId,
    ) -> Result<Project, ProjectFailureKind> {
        let entry = self
            .registry
            .apply(umbrella_project_id, id, RegistryOperation::Quitar, None)
            .await?;
        Ok(entry.project)
    }
}

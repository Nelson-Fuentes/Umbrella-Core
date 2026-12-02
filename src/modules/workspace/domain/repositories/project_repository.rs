use async_trait::async_trait;

use super::super::{
    entities::{project::Project, project_group::ProjectGroup},
    enums::project_status::ProjectStatus,
    value_objects::config_item::UmbrellaProjectConfigItem,
};
use crate::shared_kernel::{ProjectId, UserId};

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum ProjectFailureKind {
    #[error("Inicia sesión para ver tus proyectos")]
    Unauthenticated,
    #[error("Proyecto no encontrado")]
    NotFound,
    #[error("No pudimos leer o guardar tus proyectos")]
    InvalidData,
    #[error("No tienes permisos para administrar el proyecto")]
    SinPermisos,
    #[error("Ya existe un proyecto con ese título para el propietario")]
    TituloDuplicado,
    #[error("No pudimos comunicarnos con GitHub")]
    ErrorConexion,
}

pub(crate) struct ProjectPage {
    pub items: Vec<Project>,
    pub next_cursor: Option<String>,
    pub has_more: bool,
}

pub(crate) struct AddProjectPreview {
    pub project: Project,
    pub config_items: Vec<UmbrellaProjectConfigItem>,
}

#[async_trait]
pub(crate) trait ProjectRepository: Send + Sync {
    async fn list_groups(&self, user_id: UserId) -> Result<Vec<ProjectGroup>, ProjectFailureKind>;

    async fn get(&self, id: &ProjectId) -> Result<Option<Project>, ProjectFailureKind>;

    async fn list_projects(
        &self,
        group: ProjectStatus,
        cursor: Option<&str>,
        search_term: Option<&str>,
    ) -> Result<ProjectPage, ProjectFailureKind>;

    async fn preview_add_project(
        &self,
        id: &ProjectId,
    ) -> Result<AddProjectPreview, ProjectFailureKind>;

    async fn add_project(&self, id: &ProjectId) -> Result<Project, ProjectFailureKind>;

    async fn create_project(
        &self,
        title: &str,
        owner: &str,
    ) -> Result<Project, ProjectFailureKind>;

    async fn remove_project(&self, id: &ProjectId) -> Result<Project, ProjectFailureKind>;
}

pub(crate) fn matches_search(title: &str, search_term: Option<&str>) -> bool {
    search_term.is_none_or(|term| title.to_lowercase().contains(&term.trim().to_lowercase()))
}

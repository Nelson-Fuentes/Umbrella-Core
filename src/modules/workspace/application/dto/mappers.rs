use time::format_description::well_known::Rfc3339;

use super::super::super::domain::{
    entities::{project::{Project, ProjectVisibility}, project_group::ProjectGroup},
    enums::{availability::Availability, project_status::ProjectStatus},
    errors::WorkspaceError,
    repositories::project_repository::ProjectFailureKind,
};
use super::{ProjectGroupView, ProjectView, WorkspaceErrorView};

pub(crate) fn project_view(project: Project) -> Result<ProjectView, WorkspaceError> {
    let node_id = project.node_id.as_str().to_owned();
    let added_at = project.added_at
        .map(|date| date.format(&Rfc3339))
        .transpose()
        .map_err(|_| WorkspaceError::InvalidData)?;

    Ok(ProjectView {
        id: node_id.clone(),
        name: project.title.clone(),
        node_id,
        title: project.title,
        owner: project.owner,
        number: project.number,
        visibility: match project.visibility {
            ProjectVisibility::Publico => "publico",
            ProjectVisibility::Privado => "privado",
        }.into(),
        html_url: project.html_url,
        status: match project.status {
            ProjectStatus::PendienteDeAgregar => "pendiente_de_agregar",
            ProjectStatus::Agregado => "agregado",
        }.into(),
        availability: match project.availability {
            Availability::Disponible => "disponible",
            Availability::NoDisponible => "no_disponible",
        }.into(),
        added_at,
        description: project.description,
        last_activity: project.last_activity
            .format(&Rfc3339)
            .map_err(|_| WorkspaceError::InvalidData)?,
    })
}

pub(crate) fn group_view(group: ProjectGroup) -> Result<ProjectGroupView, WorkspaceError> {
    Ok(ProjectGroupView {
        id: group.id,
        name: group.name,
        projects: group.projects.into_iter().map(project_view).collect::<Result<_, _>>()?,
    })
}

impl From<WorkspaceError> for WorkspaceErrorView {
    fn from(error: WorkspaceError) -> Self {
        let code = match &error {
            WorkspaceError::Unauthenticated
            | WorkspaceError::Project(ProjectFailureKind::Unauthenticated) => "unauthenticated",
            WorkspaceError::NotFound | WorkspaceError::Project(ProjectFailureKind::NotFound) => {
                "not_found"
            }
            WorkspaceError::InvalidData | WorkspaceError::Project(ProjectFailureKind::InvalidData) => {
                "internal"
            }
            WorkspaceError::Project(ProjectFailureKind::SinPermisos) => "sin_permisos",
            WorkspaceError::Project(ProjectFailureKind::TituloDuplicado) => "titulo_duplicado",
            WorkspaceError::Project(ProjectFailureKind::ErrorConexion) => "error_conexion",
        };

        Self { code: code.into(), message: error.to_string() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_session_failure_keeps_its_public_code() {
        let error = WorkspaceError::from(ProjectFailureKind::Unauthenticated);
        let view = WorkspaceErrorView::from(error);
        assert_eq!(view.code, "unauthenticated");
    }
}

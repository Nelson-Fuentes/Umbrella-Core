use time::{Date, Month};

use super::super::super::domain::{
    entities::{project::{Project, ProjectVisibility}, project_group::ProjectGroup},
    enums::{availability::Availability, project_status::ProjectStatus},
};
use crate::shared_kernel::ProjectId;

pub(crate) struct MockProjectsDatasource(pub Vec<ProjectGroup>);

impl MockProjectsDatasource {
    pub(crate) fn new(empty: bool) -> Self {
        if empty {
            return Self(Vec::new());
        }

        Self(vec![
            group(
                "umbrella-specification",
                "Umbrella-Specification",
                vec![
                    project("workspace-plan", "Plan de arquitectura del workspace", "Diseño de los módulos del workspace.", 7),
                    project("login", "Login y gestión de sesión", "Acceso y ciclo de vida de la sesión.", 8),
                    project("vault-knowledge", "Base de conocimiento del Vault", "Reglas y documentación del proyecto.", 6),
                    project("api-gateway", "Documentación API Gateway", "Contratos del API Gateway.", 5),
                ],
            ),
            group(
                "umbrella-vault",
                "Umbrella Vault",
                vec![
                    project("visual-identity", "Módulo identidad visual", "Identidad visual de Umbrella.", 4),
                    project("submodules", "Sincronización de submódulos", "Seguimiento y actualización de los submódulos.", 3),
                ],
            ),
            group(
                "ungrouped",
                "Sin carpeta",
                vec![
                    project("session-history", "Exportar historial de sesión", "Exportación del historial de sesiones.", 2),
                    project("onboarding", "Notas de incorporación al proyecto", "Notas de incorporación del equipo.", 1),
                ],
            ),
        ])
    }
}

fn group(id: &str, name: &str, projects: Vec<Project>) -> ProjectGroup {
    ProjectGroup { id: id.into(), name: name.into(), projects }
}

fn project(id: &str, title: &str, description: &str, day: u8) -> Project {
    Project {
        node_id: ProjectId::new(id).expect("fixture project ID"),
        title: title.into(),
        owner: "umbrella".into(),
        number: i32::from(day),
        visibility: ProjectVisibility::Publico,
        html_url: format!("https://github.com/users/umbrella/projects/{day}"),
        status: ProjectStatus::PendienteDeAgregar,
        availability: Availability::Disponible,
        added_at: None,
        description: description.into(),
        last_activity: Date::from_calendar_date(2026, Month::November, day)
            .expect("fixture date")
            .midnight()
            .assume_utc(),
    }
}

use crate::shared_kernel::ProjectId;
use time::{Date, Month};

use super::super::super::domain::{
    entities::{project::Project, project_group::ProjectGroup},
    enums::project_status::ProjectStatus::{self, Active, Archived, Paused},
};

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
                    project(
                        "workspace-plan",
                        "Plan de arquitectura del workspace",
                        "Diseño de los módulos del workspace.",
                        7,
                        Active,
                    ),
                    project(
                        "login",
                        "Login y gestión de sesión",
                        "Acceso y ciclo de vida de la sesión.",
                        8,
                        Active,
                    ),
                    project(
                        "vault-knowledge",
                        "Base de conocimiento del Vault",
                        "Reglas y documentación del proyecto.",
                        6,
                        Paused,
                    ),
                    project(
                        "api-gateway",
                        "Documentación API Gateway",
                        "Contratos del API Gateway.",
                        5,
                        Archived,
                    ),
                ],
            ),
            group(
                "umbrella-vault",
                "Umbrella Vault",
                vec![
                    project(
                        "visual-identity",
                        "Módulo identidad visual",
                        "Identidad visual de Umbrella.",
                        4,
                        Active,
                    ),
                    project(
                        "submodules",
                        "Sincronización de submódulos",
                        "Seguimiento y actualización de submódulos.",
                        3,
                        Active,
                    ),
                ],
            ),
            group(
                "ungrouped",
                "Sin carpeta",
                vec![
                    project(
                        "session-history",
                        "Exportar historial de sesión",
                        "Exportación del historial de sesiones.",
                        2,
                        Paused,
                    ),
                    project(
                        "onboarding",
                        "Notas de onboarding",
                        "Notas de incorporación al proyecto.",
                        1,
                        Archived,
                    ),
                ],
            ),
        ])
    }
}

fn group(id: &str, name: &str, projects: Vec<Project>) -> ProjectGroup {
    ProjectGroup {
        id: id.into(),
        name: name.into(),
        projects,
    }
}

fn project(id: &str, name: &str, description: &str, day: u8, status: ProjectStatus) -> Project {
    Project {
        id: ProjectId::new(id).expect("fixture project ID"),
        name: name.into(),
        description: description.into(),
        last_activity: Date::from_calendar_date(2026, Month::November, day)
            .expect("fixture date")
            .midnight()
            .assume_utc(),
        status,
    }
}

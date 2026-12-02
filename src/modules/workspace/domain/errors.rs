use super::repositories::project_repository::ProjectFailureKind;

#[derive(Debug, thiserror::Error)]
pub(crate) enum WorkspaceError {
    #[error("Inicia sesión para ver tus proyectos")]
    Unauthenticated,
    #[error("Proyecto no encontrado")]
    NotFound,
    #[error("No pudimos leer tus proyectos")]
    InvalidData,
    #[error(transparent)]
    Project(#[from] ProjectFailureKind),
}

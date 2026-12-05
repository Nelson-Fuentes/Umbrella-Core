pub mod entities;
pub mod enums;
pub mod ports;
pub mod repositories;
pub mod value_objects;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProjectConfigError {
    #[error("Se requiere una sesión autenticada")]
    NotAuthenticated,
    #[error("El proyecto no está registrado")]
    ProjectNotFound,
    #[error("Configura primero el repositorio de especificaciones")]
    Unconfigured,
    #[error("Actualiza Umbrella antes de guardar esta configuración")]
    ToolOutdated,
    #[error("El workflow debe contener al menos un estado")]
    EmptyWorkflow,
    #[error("Los estados deben tener nombres no vacíos y únicos")]
    InvalidStatusName,
    #[error("El repositorio requiere permisos de administración")]
    AdminRequired,
    #[error("El nombre de repositorio ya existe")]
    NombreDuplicado,
    #[error("No se pudo publicar el repositorio local")]
    ErrorPublicacion,
    #[error("Confirma el reemplazo del repositorio")]
    ConfirmationRequired,
    #[error("La selección de repositorio no es válida")]
    InvalidRepository,
    #[error("GitHub devolvió HTTP {0}")]
    RemoteStatus(u16),
    #[error(
        "GitHub devolvió HTTP 404 y la sesión no tiene el permiso «repo». Vuelve a iniciar sesión para otorgarlo."
    )]
    RepositoryScopeRequired,
    #[error(
        "GitHub devolvió HTTP 404. Comprueba que el repositorio o la organización existe y que tu cuenta tiene acceso."
    )]
    RemoteRepositoryNotFound,
    #[error(
        "GitHub devolvió HTTP 404 al escribir .umbrella/config.json. Comprueba los permisos de escritura y la rama predeterminada del repositorio."
    )]
    RemoteContentsNotWritable,
    #[error("No se pudo completar la solicitud a GitHub")]
    RemoteUnavailable,
    #[error("El archivo de configuración no es válido")]
    InvalidConfiguration,
    #[error("No se pudo acceder al registro local de proyectos")]
    Registry,
    #[error(
        "La configuración se guardó en GitHub, pero falló el registro local. Puedes volver a guardar para reintentar el registro."
    )]
    SetupRegistrationFailed,
    #[error("No se pudo inspeccionar el repositorio git local")]
    LocalGit,
    #[error("Elige una carpeta contenedora existente y un nombre de carpeta válido")]
    InvalidCloneDestination,
    #[error("La carpeta de destino está ocupada. Elige otra carpeta.")]
    CloneDestinationOccupied,
    #[error("No se pudo clonar el repositorio de especificaciones")]
    CloneFailed,
    #[error("No se pudo clonar el repositorio de especificaciones. {0}")]
    CloneGitFailure(&'static str),
    #[error("Se canceló el clonado")]
    CloneCancelled,
}

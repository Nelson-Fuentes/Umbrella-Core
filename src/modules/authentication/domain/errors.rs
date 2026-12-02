#[derive(Debug, thiserror::Error)]
pub(crate) enum AuthenticationError {
    #[error("Datos de autenticación inválidos")]
    InvalidData,
    #[error("No encontramos el recurso de autenticación solicitado")]
    NotFound,
    #[error("No pudimos conectar con el proveedor de identidad")]
    ProviderUnavailable,
    #[error("La conexión con el proveedor de identidad se interrumpió")]
    ProviderTransport,
    #[error("Configura UMBRELLA_GITHUB_CLIENT_ID para iniciar sesión con GitHub.")]
    MissingGithubClientId,
    #[error("El proveedor rechazó la sesión")]
    InvalidToken,
    #[error("El almacén seguro no está disponible")]
    SecureStorageUnavailable,
    #[error("No pudimos guardar o leer los datos de autenticación")]
    Persistence,
    #[error("Hay demasiados intentos de inicio de sesión activos")]
    TooManyAttempts,
    #[error("No pudimos inicializar la autenticación")]
    Initialization,
}

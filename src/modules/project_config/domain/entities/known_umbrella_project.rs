use time::OffsetDateTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownUmbrellaProject {
    pub id: String,
    pub provider: String,
    pub owner: String,
    pub name: String,
    /// Título del proyecto de GitHub con el que se muestra en Umbrella.
    pub display_name: Option<String>,
    pub local_path: Option<String>,
    pub is_active: bool,
    pub last_opened_at: OffsetDateTime,
}

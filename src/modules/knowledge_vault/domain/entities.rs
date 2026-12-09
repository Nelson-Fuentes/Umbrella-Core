use std::path::{Path, PathBuf};

pub use structure::{EstructuraDetectada, ScanEvent};
#[path = "entities/structure.rs"]
mod structure;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vault {
    pub root: PathBuf,
    pub config: VaultConfig,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultConfig {
    pub managed_submodule: Option<bool>,
    pub mode: VaultMode,
    pub location: PathBuf,
    pub origin: VaultOrigin,
    pub rules_path: Option<PathBuf>,
    pub estructura_detectada: Option<EstructuraDetectada>,
}

impl VaultConfig {
    pub(crate) fn excludes_feed_source(&self, path: &Path, vault_owned_paths: &[PathBuf]) -> bool {
        if self.location != Path::new(".") {
            return path.starts_with(&self.location);
        }
        path.starts_with(".obsidian")
            || self.rules_path.as_deref() == Some(path)
            || vault_owned_paths.iter().any(|owned| {
                !owned.as_os_str().is_empty() && owned != Path::new(".") && path.starts_with(owned)
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultMode {
    Submodule,
    SameRepo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultOrigin {
    Existing,
    NewEmpty,
    NewTemplate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteStatus {
    Draft,
    Approved,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct NotaVault {
    pub path: PathBuf,
    pub status: Option<NoteStatus>,
    pub revisado: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReglasVault {
    pub contenido: String,
    pub revisado: bool,
}

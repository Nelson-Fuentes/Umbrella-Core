use std::{
    io,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use super::entities::{EstructuraDetectada, NotaVault, ReglasVault, VaultConfig};

pub(crate) trait NoteFiles {
    fn paths(&self, vault: &Path) -> io::Result<Vec<PathBuf>>;
    fn read(&self, vault: &Path, path: &Path) -> io::Result<String>;
    fn note(&self, path: &Path, content: &str) -> io::Result<NotaVault>;
    fn with_status(&self, content: &str, status: super::entities::NoteStatus) -> Result<String, String>;
    fn replace(&self, vault: &Path, path: &Path, expected: &str, contents: &str) -> io::Result<bool>;
}

pub(crate) trait FeedRepository {
    fn sources(&self, root: &Path) -> Result<Vec<PathBuf>, String>;
    fn pending(&self, root: &Path, scope: &Path) -> Result<bool, String>;
    fn diverged(&self, root: &Path) -> Result<bool, String>;
    fn remote_advanced(&self, root: &Path) -> Result<bool, String>;
    fn check_write(&self, vault: &Path) -> Result<(), String>;
    fn check_publish_branch(&self, root: &Path) -> Result<(), String>;
    fn publish(&self, root: &Path, paths: &[PathBuf], message: &str) -> Result<(), String>;
}

pub(crate) struct RegisteredSubmodule {
    pub path: PathBuf,
    pub name: String,
    pub url: Option<String>,
}

pub(crate) trait GitPort {
    fn registered_submodule(
        &self,
        root: &Path,
        location: &Path,
    ) -> Result<Option<RegisteredSubmodule>, String>;

    fn is_project_repository(&self, root: &Path, url: &str) -> Result<bool, String>;

    fn preview_repository(
        &self,
        url: &str,
        cancelled: &AtomicBool,
        inspect: &mut dyn FnMut(&Path) -> Result<(), String>,
    ) -> Result<(), String>;

    fn add_submodule(
        &self,
        root: &Path,
        url: &str,
        path: &Path,
        persist: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<(), String>;
}

pub(crate) trait StructureScanner {
    fn scan(
        &self,
        root: &Path,
        rules_paths: Vec<PathBuf>,
        cancelled: &AtomicBool,
        progress: &mut dyn FnMut(&EstructuraDetectada),
    ) -> io::Result<EstructuraDetectada>;
}

pub(crate) trait FsPort {
    fn initialize_obsidian(&self, root: &Path) -> io::Result<()>;
    fn initialize_vault(
        &self,
        destination: &Path,
        new_repository: bool,
        populate: &mut dyn FnMut(&Path) -> Result<(), String>,
        persist: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<(), String>;
    fn validate_vault_directory(&self, root: &Path, location: &Path) -> Result<(), String>;
    fn with_vault_directory(
        &self,
        root: &Path,
        location: &Path,
        persist: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<(), String>;
    fn write_atomic(&self, path: &Path, contents: &[u8]) -> io::Result<()>;
    fn read_note(&self, path: &Path) -> io::Result<NotaVault>;
    fn persist_structure(
        &self,
        root: &Path,
        summary: &EstructuraDetectada,
        rules_paths: Vec<PathBuf>,
        draft: bool,
        persist: &mut dyn FnMut(Option<PathBuf>) -> Result<(), String>,
    ) -> Result<(), String>;
}

pub(crate) trait TemplatePort {
    fn copy_into(&self, empty_root: &Path) -> io::Result<()>;
}

pub(crate) trait RulesFiles: FsPort {
    fn read_rules(&self, root: &Path, path: &Path) -> Result<Option<(ReglasVault, bool)>, String>;
    fn save_rules(&self, root: &Path, path: &Path, content: &str) -> Result<(), String>;
}

#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RuleFile {
    Missing,
    Text(String),
    Link(PathBuf),
}

pub(crate) trait SymlinkPort {
    fn link_file(&self, target: &Path, link: &Path) -> io::Result<()>;
    fn inspect(&self, path: &Path) -> io::Result<RuleFile>;
    fn replace(&self, path: &Path, temporary: &Path) -> io::Result<()>;
    fn write(&self, path: &Path, content: &str) -> io::Result<()>;
    fn remove(&self, path: &Path) -> io::Result<()>;
}

pub(crate) trait VaultConfigRepository {
    fn project_root(&self, project_id: &str) -> Result<PathBuf, String>;
    fn read(&self, root: &Path) -> Result<Option<VaultConfig>, String>;
    fn save(&self, root: &Path, config: &VaultConfig) -> Result<(), String>;
}

pub(crate) trait VaultRemovalRepository: VaultConfigRepository {
    fn clear(&self, root: &Path) -> Result<(), String>;
}

pub(crate) trait SubmoduleRemoval {
    fn detach(
        &self,
        root: &Path,
        path: &Path,
        persist: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<(), String>;
}

use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};

use super::adapters::fs::parse_note_with;
use crate::{
    knowledge_vault::domain::{entities::{NotaVault, NoteStatus}, note_workflow::NoteWorkflow, ports::NoteFiles},
    shared_kernel::{note_frontmatter, write_atomic},
};

pub(crate) struct NoteWatcher(pub NoteWorkflow);

impl NoteFiles for NoteWatcher {
    fn paths(&self, vault: &Path) -> io::Result<Vec<PathBuf>> {
        let mut pending = vec![vault.to_path_buf()];
        let mut paths = Vec::new();
        while let Some(folder) = pending.pop() {
            for entry in fs::read_dir(folder)? {
                let entry = entry?;
                if entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                let kind = entry.file_type()?;
                let path = entry.path();
                if kind.is_dir() && !path.join(".git").exists() {
                    pending.push(path);
                } else if kind.is_file() && markdown(&path) {
                    paths.push(
                        path.strip_prefix(vault)
                            .expect("walk stays within vault")
                            .into(),
                    );
                }
            }
        }
        paths.sort();
        Ok(paths)
    }

    fn read(&self, vault: &Path, path: &Path) -> io::Result<String> {
        fs::read_to_string(target(vault, path)?)
    }

    fn note(&self, path: &Path, content: &str) -> io::Result<NotaVault> {
        parse_note_with(path, content, &self.0)
    }

    fn with_status(&self, content: &str, status: NoteStatus) -> Result<String, String> {
        let header = note_frontmatter::fields(content).map_err(|error| error.to_string())?;
        let key = self.0.field_for(|key| header.contains_key(key));
        let value = match status {
            NoteStatus::Draft => &self.0.pending,
            NoteStatus::Approved => &self.0.approved,
        };
        super::note_edit::with_status(content, key, value)
    }

    fn replace(
        &self,
        vault: &Path,
        path: &Path,
        expected: &str,
        contents: &str,
    ) -> io::Result<bool> {
        let target = target(vault, path)?;
        if fs::read_to_string(&target)? != expected {
            return Ok(false);
        }
        write_atomic(&target, contents.as_bytes())?;
        Ok(true)
    }
}

fn markdown(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
}

fn target(vault: &Path, path: &Path) -> io::Result<PathBuf> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "Ruta de nota no válida");
    if !markdown(path) {
        return Err(invalid());
    }
    let mut target = vault.to_path_buf();
    for part in path.components() {
        let Component::Normal(name) = part else {
            return Err(invalid());
        };
        if name.to_string_lossy().starts_with('.') {
            return Err(invalid());
        }
        target.push(name);
        let kind = fs::symlink_metadata(&target)?.file_type();
        if kind.is_symlink() || (kind.is_dir() && target.join(".git").exists()) {
            return Err(invalid());
        }
    }
    if !target.is_file() {
        return Err(invalid());
    }
    Ok(target)
}

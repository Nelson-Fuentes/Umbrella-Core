use std::path::{Path, PathBuf};

use super::start_feed::VaultScope;
use crate::knowledge_vault::domain::{entities::NoteStatus, ports::NoteFiles};

pub(crate) fn execute(
    files: &impl NoteFiles,
    vault: &Path,
    scope: &VaultScope,
    paths: &[String],
) -> Vec<(String, PathBuf, bool)> {
    paths
        .iter()
        .filter_map(|path| {
            let relative = if scope.location == Path::new(".") {
                Path::new(path)
            } else {
                Path::new(path).strip_prefix(&scope.location).ok()?
            };
            if !scope.owns(relative) {
                return None;
            }
            let content = files.read(vault, relative).ok()?;
            let note = files.note(relative, &content).ok()?;
            (note.status == Some(NoteStatus::Draft))
                .then(|| (path.clone(), note.path, note.revisado))
        })
        .collect()
}

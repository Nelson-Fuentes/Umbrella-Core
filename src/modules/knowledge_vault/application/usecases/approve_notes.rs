use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use super::{
    list_notes::{NoteResult, error, hash},
    start_feed::VaultScope,
};
use crate::knowledge_vault::domain::{entities::NoteStatus, ports::NoteFiles};

pub(crate) struct ApprovalItem {
    pub path: PathBuf,
    pub restored: String,
    pub approved_hash: u64,
}

pub(crate) fn execute(
    files: &impl NoteFiles,
    vault: &Path,
    scope: &VaultScope,
    ids: &[PathBuf],
    confirm_reviewed: bool,
) -> Result<(NoteResult, Vec<ApprovalItem>), String> {
    let mut pending = Vec::new();
    let mut result = NoteResult::default();
    for path in ids.iter().collect::<BTreeSet<_>>() {
        if !scope.owns(path) {
            return Err(error(path, "La nota no pertenece al Vault."));
        }
        let original = files
            .read(vault, path)
            .map_err(|reason| error(path, reason))?;
        let note = files
            .note(path, &original)
            .map_err(|reason| error(path, reason))?;
        if note.status != Some(NoteStatus::Draft) {
            result.skipped.push(path.clone());
            continue;
        }
        if note.revisado && !confirm_reviewed {
            return Err(error(path, "reviewed_note_needs_confirmation"));
        }
        let approved = files
            .with_status(&original, NoteStatus::Approved)
            .map_err(|reason| error(path, reason))?;
        pending.push((path, original, approved));
    }
    let mut journal = Vec::new();
    for (path, original, approved) in pending {
        if matches!(files.replace(vault, path, &original, &approved), Ok(true)) {
            journal.push(ApprovalItem {
                path: path.clone(),
                restored: original,
                approved_hash: hash(&approved),
            });
        } else {
            result.skipped.push(path.clone());
        }
    }
    result.count = journal.len();
    Ok((result, journal))
}

#[cfg(test)]
#[path = "approve_notes_tests.rs"]
mod tests;

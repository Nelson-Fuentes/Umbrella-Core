use std::path::Path;

use super::{
    approve_notes::ApprovalItem,
    list_notes::{NoteResult, hash},
};
use crate::knowledge_vault::domain::{entities::NoteStatus, ports::NoteFiles};

pub(crate) fn execute(
    files: &impl NoteFiles,
    vault: &Path,
    items: Vec<ApprovalItem>,
) -> NoteResult {
    let mut result = NoteResult::default();
    for item in items {
        if let Ok(content) = files.read(vault, &item.path)
            && hash(&content) == item.approved_hash
            && files.note(&item.path, &content).is_ok_and(|note| note.status == Some(NoteStatus::Approved))
            && files.note(&item.path, &item.restored).is_ok_and(|note| note.status == Some(NoteStatus::Draft))
            && matches!(
                files.replace(vault, &item.path, &content, &item.restored),
                Ok(true)
            )
        {
            result.count += 1;
        } else {
            result.skipped.push(item.path);
        }
    }
    result
}

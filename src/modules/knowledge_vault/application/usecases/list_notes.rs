use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};

use serde::Serialize;

use crate::{
    knowledge_vault::domain::{
        entities::{NotaVault, NoteStatus},
        ports::NoteFiles,
    },
    shared_kernel::note_frontmatter,
};

#[derive(Serialize)]
pub struct NoteView {
    #[serde(flatten)]
    pub note: NotaVault,
    pub title: String,
    pub revision: String,
}

pub(super) fn hash(content: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    content.hash(&mut hasher);
    hasher.finish()
}

pub(crate) fn read_note(
    files: &impl NoteFiles,
    vault: &Path,
    scope: &super::start_feed::VaultScope,
    path: &Path,
) -> Result<String, String> {
    if !scope.owns(path) {
        return Err(error(path, "La nota no pertenece al Vault."));
    }
    files
        .read(vault, path)
        .map_err(|reason| error(path, reason))
}

pub(crate) fn execute(
    files: &impl NoteFiles,
    vault: &Path,
    scope: &super::start_feed::VaultScope,
    status: Option<NoteStatus>,
    folder: Option<&Path>,
) -> Result<Vec<NoteView>, String> {
    let paths = files.paths(vault).map_err(|error| error.to_string())?;
    let mut notes = Vec::new();
    for path in paths.into_iter().filter(|path| scope.owns(path)) {
        if folder.is_some_and(|folder| !path.starts_with(folder)) {
            continue;
        }
        let content = match files.read(vault, &path) {
            Ok(content) => content,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        let note = files.note(&path, &content).unwrap_or(NotaVault {
            path,
            status: None,
            revisado: false,
        });
        if status.is_none() || status == note.status {
            notes.push(NoteView {
                title: note_title(&note.path, &content),
                note,
                revision: format!("{:016x}", hash(&content)),
            });
        }
    }
    Ok(notes)
}

fn note_title(path: &Path, content: &str) -> String {
    let body = match note_frontmatter::header_range(content) {
        Ok(Some(header)) => content[header.end..]
            .split_once('\n')
            .map_or("", |(_, body)| body),
        Ok(None) => content.trim_start_matches('\u{feff}'),
        Err(_) => "",
    };
    let mut fence = None;
    let mut paragraph = Vec::new();
    let mut comment = false;
    for raw in body.lines() {
        let trimmed = raw.trim_start_matches(' ');
        let line = trimmed.trim_end();
        let indented = trimmed.starts_with('\t') || raw.len() - trimmed.len() > 3;
        if let Some((marker, minimum)) = fence {
            if !indented && line.len() >= minimum && line.bytes().all(|byte| byte == marker) {
                fence = None;
            }
            continue;
        }
        if comment || line.starts_with("<!--") {
            comment = !line.contains("-->");
            paragraph.clear();
            continue;
        }
        if indented {
            paragraph.clear();
            continue;
        }
        if let Some(marker @ (b'`' | b'~')) = line.bytes().next() {
            let length = line.bytes().take_while(|byte| *byte == marker).count();
            if length >= 3 {
                fence = Some((marker, length));
                paragraph.clear();
                continue;
            }
        }
        if let Some(heading) = line
            .strip_prefix('#')
            .filter(|text| text.starts_with([' ', '\t']))
        {
            let heading = heading.trim();
            let without_hashes = heading.trim_end_matches('#');
            let title = if without_hashes.ends_with([' ', '\t']) {
                without_hashes.trim_end()
            } else {
                heading
            };
            if !title.is_empty() && !title.bytes().all(|byte| byte == b'#') {
                return title.to_owned();
            }
        }
        if !paragraph.is_empty() && !line.is_empty() && line.bytes().all(|byte| byte == b'=') {
            return paragraph.join(" ");
        }
        if line.is_empty() || line.starts_with(['#', '>', '-', '*', '+', '<']) {
            paragraph.clear();
        } else {
            paragraph.push(line);
        }
    }
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub(super) fn error(path: &Path, reason: impl std::fmt::Display) -> String {
    format!("{}: {reason}", path.display())
}

#[derive(Default, Serialize)]
pub struct NoteResult {
    pub count: usize,
    pub skipped: Vec<PathBuf>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_uses_first_heading_outside_metadata_and_code() {
        let markdown = "\u{feff}---\r\ntitle: |\r\n  # Metadata\r\n...\r\n\
            ## Subtítulo\n~~~md\n# Ejemplo\n~~~\n<!--\n# Comentario\n-->\n\
            # Título real ###\n# Otro";
        assert_eq!(note_title(Path::new("nota.md"), markdown), "Título real");
    }

    #[test]
    fn title_accepts_setext_or_falls_back_to_the_filename() {
        let path = Path::new("01-especificaciones/nota.md");
        assert_eq!(note_title(path, "Título\n======\n# Otro"), "Título");
        assert_eq!(note_title(path, "## Subtítulo\n\n    # Código"), "nota.md");
    }
}

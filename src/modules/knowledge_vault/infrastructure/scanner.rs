use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use super::adapters::fs::{LocalFs, parse_note_with};
use crate::knowledge_vault::application::usecases::{note_workflow, save_rules};
use crate::knowledge_vault::domain::entities::{EstructuraDetectada, NoteStatus};
use crate::knowledge_vault::domain::note_workflow::NoteWorkflow;
use crate::knowledge_vault::domain::ports::StructureScanner;

pub(crate) struct LocalScanner;

impl StructureScanner for LocalScanner {
    fn scan(
        &self,
        root: &Path,
        rules_paths: Vec<PathBuf>,
        cancelled: &AtomicBool,
        progress: &mut dyn FnMut(&EstructuraDetectada),
    ) -> io::Result<EstructuraDetectada> {
        let workflow = save_rules::current(&LocalFs, root, rules_paths)
            .map(|rules| note_workflow::resolve(&rules))
            .unwrap_or_default();
        scan_with_workflow(root, cancelled, progress, &workflow)
    }
}

const SAMPLE_LIMIT: usize = 500;

#[cfg(test)]
fn scan(
    root: &Path,
    cancelled: &AtomicBool,
    mut progress: impl FnMut(&EstructuraDetectada),
) -> io::Result<EstructuraDetectada> {
    LocalScanner.scan(root, save_rules::candidates(None, true), cancelled, &mut progress)
}

fn scan_with_workflow(
    root: &Path,
    cancelled: &AtomicBool,
    mut progress: impl FnMut(&EstructuraDetectada),
    workflow: &NoteWorkflow,
) -> io::Result<EstructuraDetectada> {
    let mut summary = EstructuraDetectada::default();
    let mut folders = BTreeMap::new();
    let canonical_root = fs::canonicalize(root)?;
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory)? {
            if cancelled.load(Ordering::Relaxed) {
                return Ok(summary);
            }
            let entry = entry?;
            let path = entry.path();
            let relative = path.strip_prefix(root).expect("entry below scan root");
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let kind = entry.file_type()?;
            if kind.is_dir() {
                if relative == Path::new(".obsidian") {
                    summary.es_obsidian_valido = true;
                }
                if !name.starts_with('.') {
                    pending.push(path);
                }
                continue;
            }
            if matches!(
                name.to_ascii_lowercase().as_str(),
                "agents.md" | "claude.md" | "rules.md" | "reglas.md" | "llm_wiki_schema.md"
            ) && (kind.is_file()
                || kind.is_symlink()
                    && path.canonicalize().is_ok_and(|target| {
                        target.starts_with(&canonical_root) && target.is_file()
                    }))
            {
                summary.reglas_encontradas.push(relative.into());
            }
            if !kind.is_file() || !name.to_ascii_lowercase().ends_with(".md") {
                continue;
            }
            let folder = relative
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .and_then(|p| p.components().next())
                .map_or_else(
                    || ".".into(),
                    |name| name.as_os_str().to_string_lossy().into_owned(),
                );
            *summary.carpetas.entry(folder.clone()).or_default() += 1;
            summary.muestreo.total += 1;
            folders
                .entry(folder)
                .or_insert_with(Vec::<PathBuf>::new)
                .push(path);
        }
    }
    summary.reglas_encontradas.sort_by(|left, right| {
        left.components()
            .count()
            .cmp(&right.components().count())
            .then_with(|| left.cmp(right))
    });
    // Spread the sample across folders and across each folder's sorted paths.
    let groups: Vec<_> = folders
        .into_values()
        .map(|mut paths| {
            paths.sort_unstable();
            paths
        })
        .collect();
    let mut quotas = vec![0; groups.len()];
    let mut remaining = SAMPLE_LIMIT.min(summary.muestreo.total as usize);
    let mut active: Vec<_> = (0..groups.len()).collect();
    if active.len() > SAMPLE_LIMIT {
        active = (0..SAMPLE_LIMIT)
            .map(|index| index * groups.len() / SAMPLE_LIMIT)
            .collect();
    }
    while remaining > 0 {
        for &index in &active {
            quotas[index] += 1;
            remaining -= 1;
            if remaining == 0 {
                break;
            }
        }
        active.retain(|&index| quotas[index] < groups[index].len());
    }
    let selected: Vec<_> = groups
        .iter()
        .zip(quotas)
        .flat_map(|(paths, quota)| (0..quota).map(move |index| &paths[index * paths.len() / quota]))
        .collect();
    let workers = std::thread::available_parallelism()
        .map_or(2, usize::from)
        .clamp(2, 8);
    let mut links = BTreeMap::new();
    let mut names = BTreeMap::new();
    progress(&summary);
    for batch in selected.chunks(workers) {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        std::thread::scope(|scope| {
            let handles: Vec<_> = batch
                .iter()
                .map(|path| scope.spawn(|| inspect(path, workflow)))
                .collect();
            for handle in handles {
                let (status, wiki, markdown, name) =
                    handle.join().expect("note reader panicked")?;
                match status {
                    Some(NoteStatus::Approved) => summary.estados.approved += 1,
                    Some(NoteStatus::Draft) => summary.estados.draft += 1,
                    None => summary.estados.sin_estado += 1,
                }
                if wiki {
                    *links.entry("Wikilinks").or_insert(0) += 1;
                }
                if markdown {
                    *links.entry("Markdown").or_insert(0) += 1;
                }
                *names.entry(name).or_insert(0) += 1;
                summary.muestreo.leidas += 1;
            }
            Ok::<(), io::Error>(())
        })?;
        summary.convencion_enlaces = convention(&links);
        summary.convencion_nombres = convention(&names);
        progress(&summary);
    }
    Ok(summary)
}

fn convention(counts: &BTreeMap<&str, usize>) -> Option<String> {
    match counts.len() {
        0 => None,
        1 => counts.keys().next().map(ToString::to_string),
        _ => Some(format!(
            "Mixta ({})",
            counts.keys().copied().collect::<Vec<_>>().join(", ")
        )),
    }
}

fn inspect(path: &Path, workflow: &NoteWorkflow) -> io::Result<(Option<NoteStatus>, bool, bool, &'static str)> {
    let contents = fs::read(path)?;
    let contents = String::from_utf8_lossy(&contents);
    let status = parse_note_with(path, &contents, workflow)
        .ok()
        .and_then(|note| note.status);
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let convention = if name.contains(char::is_whitespace) {
        "Con espacios"
    } else if name.contains('_') {
        "snake_case"
    } else if name.contains('-') {
        "kebab-case"
    } else {
        "Sin separadores"
    };
    Ok((
        status,
        contents.contains("[[") && contents.contains("]]"),
        contents.contains("]("),
        convention,
    ))
}

#[cfg(test)]
#[path = "scanner_tests.rs"]
mod tests;

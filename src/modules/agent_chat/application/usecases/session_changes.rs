use std::{
    io::{Read, SeekFrom},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use serde::Serialize;
use similar::{ChangeTag, TextDiff};
use tokio::task::{JoinHandle, spawn_blocking};

use super::super::super::domain::{
    repositories::{ChatRepository, SnapshotCapture, StorageError},
    session_changes::{ChangeObservation, ChangeSet, SessionBaseline, SessionChange, Snapshot},
};
use super::super::{ChatError, ChatService};

const LARGE: u64 = 256 * 1024;
const CHUNK: u64 = 32 * 1024;
const DIFF_LIMIT: u64 = 2 * 1024 * 1024;
const ROWS_PER_PAGE: usize = 400;
const SCAN_INTERVAL: Duration = Duration::from_secs(1);

type PendingSnapshot = JoinHandle<(SnapshotCapture, Result<Snapshot, StorageError>)>;

pub(super) struct TurnChanges {
    repository: Arc<dyn ChatRepository>,
    id: String,
    root: PathBuf,
    capture: Option<SnapshotCapture>,
    pending: Option<PendingSnapshot>,
    previous: Snapshot,
    accumulated: ChangeSet,
    observer: Option<Box<dyn ChangeObservation>>,
    last_scan: std::time::Instant,
    transient: Vec<String>,
}

impl TurnChanges {
    pub(super) async fn start(
        repository: Arc<dyn ChatRepository>,
        id: &str,
        turn: &str,
        root: &Path,
    ) -> Option<Self> {
        let (id, turn, root) = (id.to_owned(), turn.to_owned(), root.to_path_buf());
        spawn_blocking(move || {
            let mut capture = repository.snapshot_capture(&id, &root);
            let previous = capture()?;
            repository.save_baseline(&id, &turn, &previous)?;
            let accumulated = repository.changes(&id)?;
            let observer = repository.observe_changes(&root);
            Ok::<_, StorageError>(Self {
                repository,
                id,
                root,
                capture: Some(capture),
                pending: None,
                previous,
                accumulated,
                observer,
                last_scan: std::time::Instant::now(),
                transient: Vec::new(),
            })
        })
        .await
        .ok()?
        .inspect_err(|error| tracing::warn!(%error, "Session baseline unavailable"))
        .ok()
    }

    pub(super) async fn refresh(&mut self, force: bool) -> bool {
        let mut updated = false;
        if let Some(pending) = &self.pending {
            if !force && !pending.is_finished() {
                return false;
            }
            updated = self.finish_scan(false).await;
        }
        if !force && self.last_scan.elapsed() < SCAN_INTERVAL {
            return updated;
        }
        let observed = self
            .observer
            .as_mut()
            .map(|observer| observer.drain())
            .unwrap_or_default();
        self.transient.extend(observed.transient);
        if !force
            && self.observer.is_some()
            && !observed.dirty
            && self.transient.is_empty()
            && self.last_scan.elapsed() < Duration::from_secs(5)
        {
            return updated;
        }
        let mut capture = self
            .capture
            .take()
            .unwrap_or_else(|| self.repository.snapshot_capture(&self.id, &self.root));
        self.pending = Some(spawn_blocking(move || {
            let snapshot = capture();
            (capture, snapshot)
        }));
        if force {
            updated |= self.finish_scan(true).await;
        }
        updated
    }

    async fn finish_scan(&mut self, force: bool) -> bool {
        let Some(pending) = self.pending.take() else {
            return false;
        };
        let completed = pending.await;
        self.last_scan = std::time::Instant::now();
        let Ok((capture, current)) = completed else {
            return false;
        };
        self.capture = Some(capture);
        let Ok(current) = current else {
            return false;
        };
        if force && let Some(observer) = &mut self.observer {
            self.transient.extend(observer.drain().transient);
        }
        let mut updated = self.accumulated.clone();
        record_delta(&mut updated, &self.previous, &current);
        for path in &self.transient {
            if !self.previous.contains_key(path) && !current.contains_key(path) {
                updated.entry(path.clone()).or_insert(SessionChange {
                    before: None,
                    after: None,
                    last_present: None,
                });
            }
        }
        if updated == self.accumulated {
            self.previous = current;
            self.transient.clear();
            return false;
        }
        if self.repository.save_changes(&self.id, &updated).is_err() {
            return false;
        }
        self.previous = current;
        self.accumulated = updated;
        self.transient.clear();
        true
    }
}

fn record_delta(changes: &mut ChangeSet, previous: &Snapshot, current: &Snapshot) {
    for path in previous
        .keys()
        .chain(current.keys().filter(|path| !previous.contains_key(*path)))
    {
        let (before, after) = (previous.get(path), current.get(path));
        if before == after {
            continue;
        }
        let change = changes
            .entry(path.clone())
            .or_insert_with(|| SessionChange {
                before: before.cloned(),
                after: before.cloned(),
                last_present: before.cloned(),
            });
        change.after = after.cloned();
        if let Some(after) = after {
            change.last_present = Some(after.clone());
        }
        if change.before.is_some() && change.before == change.after {
            changes.remove(path);
        }
    }
}

#[derive(Serialize)]
pub struct SessionChangeView {
    pub path: String,
    pub state: &'static str,
    pub added: Option<usize>,
    pub removed: Option<usize>,
    pub markdown: bool,
}

#[derive(Serialize)]
pub struct DiffLine {
    pub kind: &'static str,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub text: String,
}

#[derive(Serialize)]
pub struct ChangeDiff {
    pub inline: Vec<DiffLine>,
    pub split: Vec<(Option<DiffLine>, Option<DiffLine>)>,
    pub next_chunk: Option<u64>,
    pub large: bool,
    pub reason: Option<&'static str>,
}

#[derive(Serialize)]
pub struct ChangePreview {
    pub text: Option<String>,
    pub markdown: bool,
    pub next_chunk: Option<u64>,
    pub reason: Option<&'static str>,
}

impl ChatService {
    pub fn list_session_changes(
        &self,
        project: &str,
        id: &str,
    ) -> Result<Vec<SessionChangeView>, ChatError> {
        self.session(project, id)?;
        let mut views = Vec::new();
        for (path, change) in self.repository.changes(id)? {
            let markdown = is_markdown(&path);
            let counts = count_lines(self.repository.as_ref(), id, &change)?;
            views.push(SessionChangeView {
                path,
                state: change.state(),
                markdown,
                added: counts.map(|counts| counts.0),
                removed: counts.map(|counts| counts.1),
            });
        }
        Ok(views)
    }

    pub fn get_change_diff(
        &self,
        project: &str,
        id: &str,
        path: &str,
        split: bool,
        chunk: u64,
    ) -> Result<ChangeDiff, ChatError> {
        let change = self.change(project, id, path)?;
        diff(self.repository.as_ref(), id, &change, split, chunk).map_err(Into::into)
    }

    pub fn get_preview(
        &self,
        project: &str,
        id: &str,
        path: &str,
        chunk: u64,
    ) -> Result<ChangePreview, ChatError> {
        let change = self.change(project, id, path)?;
        preview(self.repository.as_ref(), id, path, &change, chunk).map_err(Into::into)
    }

    fn change(&self, project: &str, id: &str, path: &str) -> Result<SessionChange, ChatError> {
        self.session(project, id)?;
        self.repository
            .changes(id)?
            .remove(path)
            .ok_or(ChatError::Storage)
    }
}

fn is_markdown(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
}

fn read_chunk(
    repository: &dyn ChatRepository,
    id: &str,
    version: Option<&SessionBaseline>,
    offset: u64,
    limit: u64,
) -> Result<Option<String>, StorageError> {
    let Some(version) = version else {
        return Ok(Some(String::new()));
    };
    if !version.text {
        return Ok(None);
    }
    if offset >= version.bytes {
        return Ok(Some(String::new()));
    }
    let mut file = repository.open_version(id, version)?;
    file.seek(SeekFrom::Start(offset))
        .map_err(|_| StorageError)?;
    let mut data = Vec::new();
    file.take(limit + 3)
        .read_to_end(&mut data)
        .map_err(|_| StorageError)?;
    let start = if offset == 0 {
        0
    } else {
        data.iter()
            .take_while(|byte| **byte & 0b11000000 == 0b10000000)
            .count()
    };
    let mut end = data.len().min(limit as usize);
    while end < data.len() && data[end] & 0b11000000 == 0b10000000 {
        end += 1;
    }
    let data = &data[start.min(end)..end];
    Ok(if data.contains(&0) {
        None
    } else {
        String::from_utf8(data.to_vec()).ok()
    })
}

fn comparison(change: &SessionChange) -> (Option<&SessionBaseline>, Option<&SessionBaseline>) {
    (
        change.before.as_ref().or_else(|| {
            change
                .after
                .is_none()
                .then_some(change.last_present.as_ref())
                .flatten()
        }),
        change.after.as_ref(),
    )
}

fn size(before: Option<&SessionBaseline>, after: Option<&SessionBaseline>) -> u64 {
    before
        .into_iter()
        .chain(after)
        .map(|version| version.bytes)
        .max()
        .unwrap_or(0)
}

fn count_lines(
    repository: &dyn ChatRepository,
    id: &str,
    change: &SessionChange,
) -> Result<Option<(usize, usize)>, StorageError> {
    let (before, after) = comparison(change);
    match (before, after) {
        (Some(previous), None) => return Ok(previous.text.then_some((0, previous.lines))),
        (None, Some(current)) => return Ok(current.text.then_some((current.lines, 0))),
        (None, None) => return Ok(None),
        (Some(_), Some(_)) => {}
    }
    if size(before, after) > DIFF_LIMIT {
        return Ok(None);
    }
    let before = read_chunk(repository, id, before, 0, DIFF_LIMIT)?;
    let after = read_chunk(repository, id, after, 0, DIFF_LIMIT)?;
    Ok(before.zip(after).map(|(before, after)| {
        let diff = compare_text(&before, &after);
        diff.iter_all_changes()
            .fold((0, 0), |(added, removed), line| match line.tag() {
                ChangeTag::Insert => (added + 1, removed),
                ChangeTag::Delete => (added, removed + 1),
                ChangeTag::Equal => (added, removed),
            })
    }))
}

fn compare_text<'a>(before: &'a str, after: &'a str) -> TextDiff<'a, 'a, 'a, str> {
    TextDiff::configure()
        .timeout(Duration::from_millis(150))
        .diff_lines(before, after)
}

fn diff(
    repository: &dyn ChatRepository,
    id: &str,
    change: &SessionChange,
    split: bool,
    chunk: u64,
) -> Result<ChangeDiff, StorageError> {
    let (before, after) = comparison(change);
    let bytes = size(before, after);
    let large = bytes > LARGE;
    let segmented = bytes > DIFF_LIMIT;
    let limit = if segmented { CHUNK } else { DIFF_LIMIT };
    let offset = if segmented {
        chunk.saturating_mul(limit)
    } else {
        0
    };
    let mut result = ChangeDiff {
        inline: Vec::new(),
        split: Vec::new(),
        large,
        reason: None,
        next_chunk: (segmented && offset.saturating_add(limit) < bytes).then(|| chunk + 1),
    };
    if before.is_none() && after.is_none() {
        result.reason =
            Some("El archivo se creó y se eliminó antes de que se pudiera guardar una copia.");
        return Ok(result);
    }
    let old_text = read_chunk(repository, id, before, offset, limit)?;
    let new_text = read_chunk(repository, id, after, offset, limit)?;
    let Some((old_text, new_text)) = old_text.zip(new_text) else {
        result.reason = Some("Archivo binario o texto con codificación no compatible");
        result.next_chunk = None;
        return Ok(result);
    };
    let old_offset = line_offset(repository, id, before, offset)?;
    let new_offset = line_offset(repository, id, after, offset)?;
    let diff = compare_text(&old_text, &new_text);
    let window = if large && !segmented {
        let start = (chunk as usize).saturating_mul(ROWS_PER_PAGE);
        start..start.saturating_add(ROWS_PER_PAGE)
    } else {
        0..usize::MAX
    };
    let mut index = 0;
    for op in diff.ops() {
        let old = op.old_range();
        let new = op.new_range();
        let equal = op.tag() == similar::DiffTag::Equal;
        let rows = if split || equal {
            old.len().max(new.len())
        } else {
            old.len() + new.len()
        };
        let end = index + rows;
        for row in index.max(window.start)..end.min(window.end) {
            let relative = row - index;
            let old_line = (relative < old.len()).then_some(old.start + relative);
            let new_relative = if split || equal {
                Some(relative)
            } else {
                relative.checked_sub(old.len())
            };
            let new_line = new_relative
                .filter(|relative| *relative < new.len())
                .map(|relative| new.start + relative);
            if equal {
                let (old, new) = (old_line.unwrap(), new_line.unwrap());
                let old_number = Some(old + old_offset);
                let new_number = Some(new + new_offset);
                let text = diff.new_slices()[new];
                if split {
                    result.split.push((
                        Some(row_data("context", old_number, new_number, text)),
                        Some(row_data("context", old_number, new_number, text)),
                    ));
                } else {
                    result
                        .inline
                        .push(row_data("context", old_number, new_number, text));
                }
            } else {
                let left = old_line.map(|old| {
                    row_data("removed", Some(old + old_offset), None, diff.old_slices()[old])
                });
                let right = new_line.map(|new| {
                    row_data("added", None, Some(new + new_offset), diff.new_slices()[new])
                });
                if split {
                    result.split.push((left, right));
                } else {
                    result.inline.extend(left.or(right));
                }
            }
        }
        index = end;
        if index > window.end {
            result.next_chunk = Some(chunk + 1);
            break;
        }
    }
    if segmented {
        result.reason = Some("Archivo muy grande. La comparación se limita al tramo mostrado.");
    }
    Ok(result)
}

fn line_offset(
    repository: &dyn ChatRepository,
    id: &str,
    version: Option<&SessionBaseline>,
    offset: u64,
) -> Result<usize, StorageError> {
    let Some(version) =
        version.filter(|version| version.text && offset > 0 && offset < version.bytes)
    else {
        return Ok(0);
    };
    let mut prefix = repository.open_version(id, version)?.take(offset);
    let mut buffer = [0; CHUNK as usize];
    let mut lines = 0;
    loop {
        let read = prefix.read(&mut buffer).map_err(|_| StorageError)?;
        if read == 0 {
            return Ok(lines);
        }
        lines += buffer[..read].iter().filter(|&&byte| byte == b'\n').count();
    }
}

fn row_data(kind: &'static str, old: Option<usize>, new: Option<usize>, text: &str) -> DiffLine {
    DiffLine {
        kind,
        old_line: old.map(|index| index + 1),
        new_line: new.map(|index| index + 1),
        text: text.trim_end_matches(['\r', '\n']).to_owned(),
    }
}

fn preview(
    repository: &dyn ChatRepository,
    id: &str,
    path: &str,
    change: &SessionChange,
    chunk: u64,
) -> Result<ChangePreview, StorageError> {
    let version = change.after.as_ref().or(change.last_present.as_ref());
    if version.is_none() {
        return Ok(ChangePreview {
            text: None,
            markdown: false,
            next_chunk: None,
            reason: Some(
                "El archivo se creó y se eliminó antes de que se pudiera guardar una copia.",
            ),
        });
    }
    let bytes = size(version, None);
    let limit = if bytes > LARGE { CHUNK } else { LARGE };
    let offset = chunk.saturating_mul(limit);
    let text = read_chunk(repository, id, version, offset, limit)?;
    Ok(ChangePreview {
        markdown: is_markdown(path) && bytes <= LARGE,
        reason: if text.is_none() {
            Some("Archivo binario o texto con codificación no compatible")
        } else if bytes > LARGE {
            Some("Archivo grande. Se muestra el original por tramos.")
        } else if !is_markdown(path) {
            Some("No hay una vista interpretada para este formato.")
        } else {
            None
        },
        next_chunk: (text.is_some() && offset.saturating_add(limit) < bytes).then(|| chunk + 1),
        text,
    })
}

#[cfg(test)]
#[path = "session_changes_tests.rs"]
mod tests;

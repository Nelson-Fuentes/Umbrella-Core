use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, Metadata},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};

use notify::{
    Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher,
    event::{CreateKind, RemoveKind},
};
use sha2::{Digest, Sha256};

use super::super::super::domain::session_changes::{
    ChangeObservation, ObservedChanges, SessionBaseline, Snapshot,
};

#[derive(Default)]
struct FileEvents {
    created: HashSet<PathBuf>,
    transient: HashSet<PathBuf>,
}

pub(super) struct Observation {
    _watcher: RecommendedWatcher,
    root: PathBuf,
    dirty: Arc<AtomicBool>,
    files: Arc<Mutex<FileEvents>>,
}

pub(super) fn observe(root: &Path) -> Option<Observation> {
    let root = root.canonicalize().ok()?;
    let prefix = root.clone();
    let dirty = Arc::new(AtomicBool::new(false));
    let files = Arc::new(Mutex::new(FileEvents::default()));
    let (mark, collect) = (dirty.clone(), files.clone());
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        let Ok(event) = event else {
            mark.store(true, Ordering::Release);
            return;
        };
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }
        for path in event.paths {
            let Ok(relative) = path.strip_prefix(&prefix) else {
                continue;
            };
            if relative.components().any(|part| part.as_os_str() == ".git") {
                continue;
            }
            mark.store(true, Ordering::Release);
            if let Ok(mut files) = collect.lock() {
                match event.kind {
                    EventKind::Create(CreateKind::File) => {
                        files.created.insert(path);
                    }
                    EventKind::Create(CreateKind::Any) if path.is_file() => {
                        files.created.insert(path);
                    }
                    EventKind::Remove(RemoveKind::File | RemoveKind::Any) => {
                        if files.created.remove(&path) {
                            files.transient.insert(path);
                        }
                    }
                    _ => {}
                }
            }
        }
    })
    .ok()?;
    watcher.watch(&root, RecursiveMode::Recursive).ok()?;
    Some(Observation {
        _watcher: watcher,
        root,
        dirty,
        files,
    })
}

impl ChangeObservation for Observation {
    fn drain(&mut self) -> ObservedChanges {
        let dirty = self.dirty.swap(false, Ordering::AcqRel);
        let transient = self
            .files
            .lock()
            .map(|mut files| std::mem::take(&mut files.transient))
            .unwrap_or_default();
        ObservedChanges {
            dirty,
            transient: transient
                .into_iter()
                .filter_map(|path| {
                    let repo = path
                        .ancestors()
                        .skip(1)
                        .find(|parent| parent.join(".git").exists())?;
                    let name = path.strip_prefix(repo).ok()?;
                    let check = Command::new("git")
                        .args(["check-ignore", "-q", "--"])
                        .arg(name)
                        .current_dir(repo)
                        .status()
                        .ok()?;
                    (check.code() == Some(1))
                        .then(|| relative_name(&self.root, &path))
                        .flatten()
                })
                .collect(),
        }
    }
}

fn relative_name(root: &Path, path: &Path) -> Option<String> {
    let parts = path
        .strip_prefix(root)
        .ok()?
        .components()
        .map(|part| part.as_os_str().to_str())
        .collect::<Option<Vec<_>>>()?;
    Some(parts.join("/"))
}

pub(super) fn directory(data: &Path, id: &str) -> PathBuf {
    data.join("chat-snapshots")
        .join(format!("{:x}", Sha256::digest(id)))
}

struct CachedVersion {
    metadata: Metadata,
    captured_at: SystemTime,
    version: SessionBaseline,
}

impl CachedVersion {
    fn reusable(&self, metadata: &Metadata, copies: &Path) -> bool {
        let Ok(modified) = metadata.modified() else {
            return false;
        };
        // Filesystems can round modification times down to the current clock tick.
        let old_enough = self
            .captured_at
            .duration_since(modified)
            .is_ok_and(|age| age >= Duration::from_secs(2));
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let identity = |metadata: &Metadata| {
                (metadata.dev(), metadata.ino(), metadata.ctime(), metadata.ctime_nsec())
            };
            if identity(metadata) != identity(&self.metadata) {
                return false;
            }
        }
        old_enough
            && self.metadata.len() == metadata.len()
            && self.metadata.modified().ok() == Some(modified)
            && copies.join(&self.version.hash).is_file()
    }
}

#[derive(Default)]
pub(super) struct Capture {
    versions: HashMap<PathBuf, CachedVersion>,
}

impl Capture {
    pub(super) fn snapshot(&mut self, root: &Path, copies: &Path) -> io::Result<Snapshot> {
        let root = root.canonicalize()?;
        fs::create_dir_all(copies)?;
        let copies = copies.canonicalize()?;
        let mut snapshot = Snapshot::new();
        let mut seen = HashSet::new();
        scan(
            &root,
            &root,
            &copies,
            &mut snapshot,
            &mut self.versions,
            &mut seen,
        )?;
        self.versions.retain(|path, _| seen.contains(path));
        Ok(snapshot)
    }
}

fn scan(
    root: &Path,
    repo: &Path,
    copies: &Path,
    snapshot: &mut Snapshot,
    versions: &mut HashMap<PathBuf, CachedVersion>,
    seen: &mut HashSet<PathBuf>,
) -> io::Result<()> {
    let output = Command::new("git")
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .current_dir(repo)
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(String::from_utf8_lossy(&output.stderr)));
    }
    for name in output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
    {
        let Ok(name) = std::str::from_utf8(name) else {
            continue;
        };
        let path = repo.join(name);
        if copies
            .ancestors()
            .nth(1)
            .is_some_and(|store| path.starts_with(store))
        {
            continue;
        }
        if path
            .ancestors()
            .take_while(|parent| *parent != repo)
            .any(|parent| parent.is_symlink())
        {
            continue;
        }
        let Some(key) = relative_name(root, &path) else {
            continue;
        };
        if snapshot.contains_key(&key) {
            continue;
        }
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                continue;
            }
            Err(error) => return Err(error),
        };
        if metadata.is_dir() && path.join(".git").exists() {
            scan(root, &path, copies, snapshot, versions, seen)?;
        }
        if metadata.is_file() {
            if !path
                .canonicalize()
                .is_ok_and(|actual| actual.starts_with(root))
            {
                continue;
            }
            if let Some(cached) = versions.get(&path)
                && cached.reusable(&metadata, copies)
            {
                snapshot.insert(key, cached.version.clone());
                seen.insert(path);
                continue;
            }
            let captured_at = SystemTime::now();
            match copy_version(&path, copies) {
                Ok(version) => {
                    snapshot.insert(key, version.clone());
                    seen.insert(path.clone());
                    versions.insert(
                        path,
                        CachedVersion { metadata, captured_at, version },
                    );
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(())
}

fn copy_version(path: &Path, copies: &Path) -> io::Result<SessionBaseline> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut input = options.open(path)?;
    if !input.metadata()?.is_file() {
        return Err(io::ErrorKind::NotFound.into());
    }
    let temporary = copies.join(uuid::Uuid::new_v4().to_string());
    let result = (|| {
        let mut output = File::create(&temporary)?;
        let mut hasher = Sha256::new();
        let mut bytes = 0;
        let mut text = true;
        let mut lines = 0;
        let mut last = b'\n';
        let mut carry = 0;
        let mut buffer = [0; 64 * 1024];
        loop {
            let read = input.read(&mut buffer[carry..])?;
            if read == 0 {
                break;
            }
            let end = carry + read;
            let fresh = &buffer[carry..end];
            output.write_all(fresh)?;
            hasher.update(fresh);
            lines += fresh.iter().filter(|byte| **byte == b'\n').count();
            last = buffer[end - 1];
            bytes += read as u64;
            if text {
                text = !fresh.contains(&0);
                carry = match std::str::from_utf8(&buffer[..end]) {
                    Err(error) if error.error_len().is_none() => {
                        buffer.copy_within(error.valid_up_to()..end, 0);
                        end - error.valid_up_to()
                    }
                    Err(_) => {
                        text = false;
                        0
                    }
                    Ok(_) => 0,
                };
            } else {
                carry = 0;
            }
        }
        drop(output);
        let hash = format!("{:x}", hasher.finalize());
        let saved = copies.join(&hash);
        if !saved.exists() {
            fs::rename(&temporary, saved)?;
        }
        Ok(SessionBaseline {
            hash,
            bytes,
            text: text && carry == 0,
            lines: lines + usize::from(last != b'\n'),
        })
    })();
    let _ = fs::remove_file(temporary);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuses_only_stable_versions_with_available_copies() {
        let directory = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let root = directory.join("repo");
        let copies = directory.join("data/copies");
        fs::create_dir_all(&root).unwrap();
        assert!(Command::new("git").args(["init", "-q"]).current_dir(&root).status().unwrap().success());
        let file = fs::OpenOptions::new().write(true).create_new(true).open(root.join("note")).unwrap();
        (&file).write_all(b"initial").unwrap();
        let modified = SystemTime::now() - Duration::from_secs(10);
        file.set_modified(modified).unwrap();
        let path = root.join("note").canonicalize().unwrap();
        let mut capture = Capture::default();
        let first = capture.snapshot(&root, &copies).unwrap();
        let captured_at = capture.versions[&path].captured_at;
        assert_eq!(capture.snapshot(&root, &copies).unwrap(), first);
        assert_eq!(capture.versions[&path].captured_at, captured_at);

        let saved = copies.join(&first["note"].hash);
        fs::remove_file(&saved).unwrap();
        assert_eq!(capture.snapshot(&root, &copies).unwrap(), first);
        assert!(saved.is_file());

        // A capture in the same timestamp window must not trust matching metadata.
        let cached = capture.versions.get_mut(&path).unwrap();
        cached.captured_at = cached.metadata.modified().unwrap();
        assert!(!cached.reusable(&fs::metadata(&path).unwrap(), &copies));

        fs::write(&path, b"changed").unwrap();
        assert_ne!(capture.snapshot(&root, &copies).unwrap(), first);
        drop(file);
        fs::remove_dir_all(directory).unwrap();
    }
}

use std::{
    collections::HashMap,
    path::Path,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use super::link_vault::{same_repo_location, validate_url};
use crate::knowledge_vault::domain::{
    entities::{EstructuraDetectada, ScanEvent},
    ports::{FsPort, GitPort, StructureScanner, VaultConfigRepository},
};

#[derive(Default)]
struct Scan {
    cancelled: AtomicBool,
    partial: Mutex<EstructuraDetectada>,
}

static SCANS: LazyLock<Mutex<HashMap<String, Arc<Scan>>>> = LazyLock::new(Mutex::default);

pub(crate) fn cancel_scan(id: &str) -> Option<EstructuraDetectada> {
    let scans = SCANS.lock().unwrap();
    let scan = scans.get(id)?;
    scan.cancelled.store(true, Ordering::Relaxed);
    let partial = scan.partial.lock().unwrap().clone();
    Some(partial)
}

pub(crate) fn execute(
    repository: &dyn VaultConfigRepository,
    git: &dyn GitPort,
    fs: &dyn FsPort,
    scanner: &dyn StructureScanner,
    project_id: &str,
    location: &Path,
    url: Option<&str>,
    mut emit: impl FnMut(ScanEvent) -> bool,
) -> Result<(), String> {
    let root = repository.project_root(project_id)?;
    let remote = match url {
        Some(url) => {
            validate_url(url)?;
            (!git.is_project_repository(&root, url)?).then_some(url)
        }
        None => None,
    };
    let location = same_repo_location(location)?;
    let configured_rules = if remote.is_none() {
        repository.read(&root)?
            .filter(|config| config.location == location)
            .and_then(|config| config.rules_path)
    } else {
        None
    };
    let id = uuid::Uuid::new_v4().to_string();
    let scan = Arc::new(Scan::default());
    SCANS.lock().unwrap().insert(id.clone(), scan.clone());
    let mut summary = EstructuraDetectada::default();
    let result = if emit(ScanEvent::Started(id.clone())) {
        let mut inspect = |path: &Path| {
            summary = scanner
                .scan(path, super::save_rules::candidates(configured_rules.clone(), location != Path::new(".")), &scan.cancelled, &mut |partial| {
                    *scan.partial.lock().unwrap() = partial.clone();
                    if !emit(ScanEvent::Progress(partial.clone())) {
                        scan.cancelled.store(true, Ordering::Relaxed);
                    }
                })
                .map_err(|error| format!("No se pudo reconocer el Vault: {error}"))?;
            Ok(())
        };
        match remote {
            Some(url) => git.preview_repository(url, &scan.cancelled, &mut inspect),
            None => fs
                .validate_vault_directory(&root, &location)
                .and_then(|()| inspect(&root.join(&location))),
        }
    } else {
        scan.cancelled.store(true, Ordering::Relaxed);
        Ok(())
    };
    let cancelled = {
        let mut scans = SCANS.lock().unwrap();
        scans.remove(&id);
        scan.cancelled.load(Ordering::Relaxed)
    };
    if cancelled {
        emit(ScanEvent::Cancelled(summary));
    } else {
        result?;
        emit(ScanEvent::Finished(summary));
    }
    Ok(())
}

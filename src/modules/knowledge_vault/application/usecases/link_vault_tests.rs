use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use super::*;
use crate::knowledge_vault::{test_fs, test_git};

const URL: &str = "https://example.invalid/vault.git";

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        Self::with_source_file("note.md")
    }

    fn with_source_file(source_file: &str) -> Self {
        let fixture = Self(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
        let source = fixture.0.join("source");
        let project = fixture.0.join("project");
        for path in [&source, &project] {
            let file = if path == &source { source_file } else { "note.md" };
            fs::create_dir_all(path).unwrap();
            git(path, &["init"]);
            fs::write(path.join(file), "# Note").unwrap();
            git(path, &["add", file]);
            let tree = git(path, &["write-tree"]);
            let initial = git(
                path,
                &[
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=test@example.invalid",
                    "commit-tree",
                    tree.trim(),
                    "-m",
                    "Fixture",
                ],
            );
            git(path, &["update-ref", "HEAD", initial.trim()]);
        }
        fixture
    }

    fn repository(&self, fail: bool) -> Repository {
        Repository {
            root: self.0.join("project"),
            fail,
            config: RefCell::new(None),
        }
    }

    fn git(&self) -> LocalGit {
        LocalGit(self.0.join("source"))
    }
}

struct LocalGit(PathBuf);

impl GitPort for LocalGit {
    fn registered_submodule(&self, root: &Path, location: &Path) -> Result<Option<RegisteredSubmodule>, String> {
        test_git().registered_submodule(root, location)
    }

    fn preview_repository(
        &self,
        _: &str,
        cancelled: &std::sync::atomic::AtomicBool,
        inspect: &mut dyn FnMut(&Path) -> Result<(), String>,
    ) -> Result<(), String> {
        test_git().preview_repository(self.0.to_str().unwrap(), cancelled, inspect)
    }

    fn is_project_repository(&self, root: &Path, url: &str) -> Result<bool, String> {
        test_git().is_project_repository(root, url)
    }

    fn add_submodule(
        &self,
        root: &Path,
        url: &str,
        path: &Path,
        persist: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<(), String> {
        assert_eq!(url, URL);
        test_git().add_submodule(root, self.0.to_str().unwrap(), path, persist)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Repository {
    root: PathBuf,
    fail: bool,
    config: RefCell<Option<VaultConfig>>,
}

impl VaultConfigRepository for Repository {
    fn project_root(&self, _: &str) -> Result<PathBuf, String> {
        Ok(self.root.clone())
    }

    fn read(&self, _: &Path) -> Result<Option<VaultConfig>, String> {
        Ok(self.config.borrow().clone())
    }

    fn save(&self, _: &Path, config: &VaultConfig) -> Result<(), String> {
        if self.fail {
            return Err("Fallo de persistencia simulado".into());
        }
        self.config.replace(Some(config.clone()));
        Ok(())
    }
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn link_external(repository: &Repository, adapter: &dyn GitPort) -> Result<Vault, String> {
    execute(
        repository,
        adapter,
        &test_fs(),
        "p",
        LinkSource::Existing(URL),
        Path::new("vault"),
    )
}

#[test]
fn links_existing_submodule_root_and_nested_folder_without_adding_a_gitlink() {
    let fixture = Fixture::new();
    let adapter = fixture.git();
    let first = fixture.repository(false);
    link_external(&first, &adapter).unwrap();
    fs::create_dir(first.root.join("vault/docs")).unwrap();
    let index = git(&first.root, &["ls-files", "--stage"]);
    let modules = fs::read(first.root.join(".gitmodules")).unwrap();

    for location in ["vault", "vault/docs"] {
        let repository = fixture.repository(false);
        let vault = execute(
            &repository, &adapter, &test_fs(), "p", LinkSource::SameRepo, Path::new(location),
        ).unwrap();
        assert_eq!(vault.config.mode, VaultMode::Submodule);
        assert_eq!(vault.config.managed_submodule, Some(false));
        assert_eq!(repository.config.into_inner(), Some(vault.config));
    }
    assert_eq!(git(&first.root, &["ls-files", "--stage"]), index);
    assert_eq!(fs::read(first.root.join(".gitmodules")).unwrap(), modules);
}

#[test]
fn recognition_is_read_only_until_confirmation_and_persists_the_draft() {
    use crate::knowledge_vault::{
        ScanEvent, application::usecases::scan_structure, test_scanner,
    };

    let fixture = Fixture::new();
    let repository = fixture.repository(false);
    let git = fixture.git();
    let mut detected = None;
    scan_structure::execute(
        &repository,
        &git,
        &test_fs(),
        &test_scanner(),
        "p",
        Path::new("vault"),
        Some(URL),
        |event| {
            if let ScanEvent::Finished(summary) = event {
                detected = Some(summary);
            }
            true
        },
    )
    .unwrap();
    let detected = detected.unwrap();
    assert_eq!(detected.carpetas["."], 1);
    assert_eq!(detected.confirmada_en, None);
    assert!(repository.config.borrow().is_none());
    assert!(!repository.root.join("vault").exists());

    let vault = execute(
        &repository,
        &git,
        &test_fs(),
        "p",
        LinkSource::Recognized(URL, detected, true),
        Path::new("vault"),
    )
    .unwrap();
    assert!(
        vault
            .config
            .estructura_detectada
            .as_ref()
            .unwrap()
            .confirmada_en
            .is_some()
    );
    assert_eq!(
        vault.config.rules_path.as_deref(),
        Some(Path::new("REGLAS.md"))
    );
    let draft = test_fs().read_note(&vault.root.join("REGLAS.md")).unwrap();
    assert_eq!(
        draft.status,
        Some(crate::knowledge_vault::domain::entities::NoteStatus::Draft)
    );
    assert_eq!(repository.config.into_inner(), Some(vault.config));
}

#[test]
fn cancelling_an_active_scan_emits_partial_results_without_linking() {
    use crate::knowledge_vault::{
        ScanEvent, application::usecases::scan_structure, test_scanner,
    };

    let fixture = Fixture::new();
    let repository = fixture.repository(false);
    let mut scan_id = None;
    let mut cancelled = false;
    scan_structure::execute(
        &repository,
        &fixture.git(),
        &test_fs(),
        &test_scanner(),
        "p",
        Path::new("vault"),
        Some(URL),
        |event| {
            match event {
                ScanEvent::Started(id) => scan_id = Some(id),
                ScanEvent::Progress(summary) => {
                    let partial = scan_structure::cancel_scan(scan_id.as_deref().unwrap());
                    assert_eq!(partial, Some(summary));
                }
                ScanEvent::Cancelled(partial) => {
                    assert_eq!(partial.muestreo.leidas, 0);
                    assert_eq!(partial.muestreo.total, 1);
                    cancelled = true;
                }
                ScanEvent::Finished(_) => panic!("scan should have been cancelled"),
            }
            true
        },
    )
    .unwrap();
    assert!(cancelled);
    assert!(scan_structure::cancel_scan(&scan_id.unwrap()).is_none());
    assert!(repository.config.into_inner().is_none());
}

#[test]
fn same_repository_registers_default_custom_and_root_without_git_changes() {
    for (requested, expected) in [
        ("", ".umbrella/.vault"),
        ("docs/wiki", "docs/wiki"),
        (".", "."),
    ] {
        let fixture = Fixture::new();
        let repository = fixture.repository(false);
        if expected != "." {
            fs::create_dir_all(repository.root.join(expected)).unwrap();
        }
        let index = git(&repository.root, &["ls-files", "--stage"]);
        let vault = execute(
            &repository,
            &fixture.git(),
            &test_fs(),
            "p",
            LinkSource::SameRepo,
            Path::new(requested),
        )
        .unwrap();
        assert_eq!(vault.config.mode, VaultMode::SameRepo);
        assert_eq!(vault.config.location, Path::new(expected));
        assert_eq!(repository.config.into_inner(), Some(vault.config));
        assert!(!repository.root.join(".gitmodules").exists());
        assert_eq!(git(&repository.root, &["ls-files", "--stage"]), index);
    }
}

#[test]
fn matching_origin_is_linked_in_place() {
    let fixture = Fixture::new();
    let repository = fixture.repository(false);
    fs::create_dir_all(repository.root.join("vault")).unwrap();
    git(
        &repository.root,
        &["remote", "add", "origin", "git@example.invalid:vault.git"],
    );
    let vault = link_external(&repository, &fixture.git()).unwrap();
    assert_eq!(vault.config.mode, VaultMode::SameRepo);
    assert!(!repository.root.join(".gitmodules").exists());
}

#[test]
fn feed_excludes_nested_vault_or_only_its_own_files_at_root() {
    let fixture = Fixture::new();
    let known = [PathBuf::from("notes")];
    for (location, excluded, included) in [
        ("docs/wiki", "docs/wiki/a.md", "docs/wiki-other/a.md"),
        (".", "notes/a.md", "specs/spec.md"),
    ] {
        let repository = fixture.repository(false);
        if location != "." {
            fs::create_dir_all(repository.root.join(location)).unwrap();
        }
        let mut vault = execute(
            &repository,
            &fixture.git(),
            &test_fs(),
            "p",
            LinkSource::SameRepo,
            Path::new(location),
        )
        .unwrap();
        assert!(
            vault
                .config
                .excludes_feed_source(Path::new(excluded), &known)
        );
        assert!(
            !vault
                .config
                .excludes_feed_source(Path::new(included), &known)
        );
        if location == "." {
            vault.config.rules_path = Some("AGENTS.md".into());
            assert!(
                vault
                    .config
                    .excludes_feed_source(Path::new("AGENTS.md"), &known)
            );
            assert!(
                vault
                    .config
                    .excludes_feed_source(Path::new(".obsidian/app.json"), &known)
            );
            assert!(
                !vault
                    .config
                    .excludes_feed_source(Path::new("README.md"), &known)
            );
        }
    }
}

#[test]
fn same_repository_rejects_invalid_folders_without_saving() {
    let fixture = Fixture::new();
    let repository = fixture.repository(false);
    for path in ["../wiki", ".git/wiki", "note.md/child"] {
        assert!(
            execute(
                &repository,
                &fixture.git(),
                &test_fs(),
                "p",
                LinkSource::SameRepo,
                Path::new(path),
            )
            .is_err()
        );
        assert!(repository.config.borrow().is_none());
    }
}

#[test]
fn same_repository_creates_missing_directory_and_links() {
    let fixture = Fixture::new();
    let repository = fixture.repository(false);
    let vault = execute(
        &repository,
        &fixture.git(),
        &test_fs(),
        "p",
        LinkSource::SameRepo,
        Path::new(""),
    )
    .unwrap();
    assert_eq!(vault.config.mode, VaultMode::SameRepo);
    assert_eq!(vault.config.location, Path::new(".umbrella/.vault"));
    assert!(repository.root.join(".umbrella/.vault").is_dir());
    assert_eq!(repository.config.into_inner(), Some(vault.config));
}

#[test]
fn links_existing_repository_locally_without_updating_head() {
    let fixture = Fixture::new();
    let repository = fixture.repository(false);
    let initial_head = git(&repository.root, &["rev-parse", "HEAD"]);
    let vault = link_external(&repository, &fixture.git()).unwrap();
    assert_eq!(vault.config.mode, VaultMode::Submodule);
    assert!(vault.root.join("note.md").is_file());
    assert!(git(&repository.root, &["ls-files", "--stage", "vault"]).starts_with("160000 "));
    assert_eq!(git(&repository.root, &["rev-parse", "HEAD"]), initial_head);
    assert_eq!(repository.config.into_inner(), Some(vault.config));
}

#[test]
fn restores_index_gitmodules_and_worktree_after_config_write_failure() {
    let fixture = Fixture::new();
    let repository = fixture.repository(true);
    fs::write(repository.root.join("note.md"), "unrelated staged work").unwrap();
    git(&repository.root, &["add", "note.md"]);
    let index = fs::read(repository.root.join(".git/index")).unwrap();
    let config = fs::read(repository.root.join(".git/config")).unwrap();
    let error = link_external(&repository, &fixture.git()).unwrap_err();
    assert!(error.starts_with("link_failed_rolled_back:"), "{error}");
    assert!(error.contains("Fallo de persistencia simulado"), "{error}");
    assert_eq!(fs::read(repository.root.join(".git/index")).unwrap(), index);
    assert_eq!(
        fs::read(repository.root.join(".git/config")).unwrap(),
        config
    );
    assert!(!repository.root.join(".gitmodules").exists());
    assert!(!repository.root.join("vault").exists());
    let modules = repository.root.join(".git/modules");
    assert!(!modules.exists() || fs::read_dir(modules).unwrap().next().is_none());
    assert_eq!(repository.config.into_inner(), None);
}

#[test]
fn new_repository_rolls_back_git_after_vault_initialization_and_failed_save() {
    let fixture = Fixture::with_source_file("README.md");
    let repository = fixture.repository(true);
    let git = fixture.git();
    let index = fs::read(repository.root.join(".git/index")).unwrap();
    let config = fs::read(repository.root.join(".git/config")).unwrap();
    let error = execute(
        &repository,
        &git,
        &test_fs(),
        "p",
        LinkSource::NewRepository {
            url: URL,
            use_template: false,
            template: &crate::knowledge_vault::test_template(&git),
        },
        Path::new("vault"),
    )
    .unwrap_err();
    assert!(error.starts_with("link_failed_rolled_back:"), "{error}");
    assert!(error.contains("Fallo de persistencia simulado"), "{error}");
    assert_eq!(fs::read(repository.root.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(repository.root.join(".git/config")).unwrap(), config);
    assert!(!repository.root.join(".gitmodules").exists());
    assert!(!repository.root.join(".git/modules").exists());
    assert!(!repository.root.join("vault").exists());
    assert!(repository.config.into_inner().is_none());
}

#[test]
fn failed_same_repo_link_removes_only_the_directories_it_created() {
    let fixture = Fixture::new();
    let repository = fixture.repository(true);
    let existing = repository.root.join("docs");
    fs::create_dir(&existing).unwrap();
    let error = execute(
        &repository,
        &fixture.git(),
        &test_fs(),
        "p",
        LinkSource::SameRepo,
        Path::new("docs/knowledge/vault"),
    )
    .unwrap_err();
    assert!(error.contains("Fallo de persistencia simulado"), "{error}");
    assert!(existing.is_dir());
    assert!(!existing.join("knowledge").exists());
}

#[test]
fn leaves_a_submodule_registered_for_another_purpose_intact() {
    let fixture = Fixture::new();
    let repository = fixture.repository(false);
    test_git()
        .add_submodule(
            &repository.root,
            fixture.git().0.to_str().unwrap(),
            Path::new("code"),
            &mut || Ok(()),
        )
        .unwrap();
    let modules = fs::read(repository.root.join(".gitmodules")).unwrap();
    let status = git(&repository.root, &["status", "--porcelain"]);
    let error = link_external(&repository, &fixture.git()).unwrap_err();
    assert!(error.contains("ya está registrado"), "{error}");
    assert_eq!(git(&repository.root, &["status", "--porcelain"]), status);
    assert_eq!(
        fs::read(repository.root.join(".gitmodules")).unwrap(),
        modules
    );
    assert!(repository.root.join("code/note.md").is_file());
    assert_eq!(repository.config.into_inner(), None);
}

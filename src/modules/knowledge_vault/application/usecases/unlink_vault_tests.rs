use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use super::{execute, preview};
use crate::{
    knowledge_vault::{
        domain::{
            entities::{VaultConfig, VaultMode},
            ports::{VaultConfigRepository, VaultRemovalRepository},
        },
        test_git,
    },
    project_config::{self, VaultMode as ConfigMode, VaultOrigin},
};

struct Fixture {
    directory: PathBuf,
    root: PathBuf,
    fail: Cell<bool>,
}

impl Fixture {
    fn new(mode: ConfigMode) -> Self {
        let directory = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let root = directory.join("project");
        let source = directory.join("source");
        fs::create_dir_all(root.join(".umbrella")).unwrap();
        fs::write(root.join(".umbrella/config.json"), r#"{"schema_version":1,"other":42}"#).unwrap();
        git(&root, &["init"]);
        if mode == ConfigMode::Submodule {
            fs::create_dir(&source).unwrap();
            git(&source, &["init"]);
            fs::write(source.join("tracked.md"), "original").unwrap();
            git(&source, &["add", "tracked.md"]);
            let tree = git(&source, &["write-tree"]);
            let commit = git(&source, &[
                "-c", "user.name=Fixture", "-c", "user.email=test@example.invalid",
                "commit-tree", tree.trim(), "-m", "Fixture",
            ]);
            git(&source, &["update-ref", "HEAD", commit.trim()]);
            git(&root, &[
                "-c", "protocol.file.allow=always", "submodule", "add", "--name",
                "custom.name", "--", source.to_str().unwrap(), "Vault Space",
            ]);
        } else {
            fs::create_dir(root.join("Vault Space")).unwrap();
        }
        fs::write(root.join("Vault Space/tracked.md"), "local change").unwrap();
        fs::write(root.join("Vault Space/draft.md"), "untracked note").unwrap();
        project_config::save_vault_configuration(&root, &project_config::VaultConfig {
            managed_submodule: Some(true),
            mode,
            origin: VaultOrigin::Existing,
            location: "Vault Space".into(),
            rules_path: None,
            estructura_detectada: None,
        }).unwrap();
        Self { directory, root, fail: Cell::new(false) }
    }

    fn remove(&self) -> Result<super::VaultRemoval, String> {
        execute(self, &test_git(), "project", &preview(self, &test_git(), "project").unwrap().unwrap())
    }

    fn assert_content(&self) {
        assert_eq!(fs::read_to_string(self.root.join("Vault Space/tracked.md")).unwrap(), "local change");
        assert_eq!(fs::read_to_string(self.root.join("Vault Space/draft.md")).unwrap(), "untracked note");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

impl VaultConfigRepository for Fixture {
    fn project_root(&self, _: &str) -> Result<PathBuf, String> {
        Ok(self.root.clone())
    }

    fn read(&self, root: &Path) -> Result<Option<VaultConfig>, String> {
        Ok(project_config::read_vault_configuration(root).unwrap().map(|config| VaultConfig {
            managed_submodule: config.managed_submodule,
            mode: match config.mode {
                ConfigMode::Submodule => VaultMode::Submodule,
                ConfigMode::SameRepo => VaultMode::SameRepo,
            },
            location: config.location,
            origin: crate::knowledge_vault::domain::entities::VaultOrigin::Existing,
            rules_path: None,
            estructura_detectada: None,
        }))
    }

    fn save(&self, _: &Path, _: &VaultConfig) -> Result<(), String> {
        unreachable!("unlink never saves a Vault")
    }
}

impl VaultRemovalRepository for Fixture {
    fn clear(&self, root: &Path) -> Result<(), String> {
        if self.fail.get() {
            return Err("No se pudo guardar".into());
        }
        project_config::clear_vault_configuration(root).map_err(|error| error.to_string())
    }
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git").current_dir(root).args(args).output().unwrap();
    assert!(output.status.success(), "{args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn detached_head_in_either_publishing_repository_prevents_all_commits() {
    use crate::knowledge_vault::{application::usecases::commit_vault, test_feed_git};

    for detached_parent in [false, true] {
        let fixture = Fixture::new(ConfigMode::Submodule);
        let root = &fixture.root;
        let vault = root.join("Vault Space");
        for repo in [root, &vault] {
            git(repo, &["config", "user.email", "test@example.invalid"]);
            git(repo, &["config", "user.name", "Fixture"]);
        }
        git(root, &["commit", "-m", "Register Vault"]);
        let (parent_head, vault_head) = (
            git(root, &["rev-parse", "HEAD"]),
            git(&vault, &["rev-parse", "HEAD"]),
        );
        let detached = if detached_parent { root } else { &vault };
        git(detached, &["checkout", "--detach"]);
        let config = fixture.read(root).unwrap().unwrap();
        let error = commit_vault::execute(&test_feed_git(), root, &config, "Notas", true, true)
            .unwrap_err();
        assert!(error.contains("HEAD separado"));
        assert!(error.contains("Cambia a una rama antes de guardar"));
        assert_eq!(git(root, &["rev-parse", "HEAD"]), parent_head);
        assert_eq!(git(&vault, &["rev-parse", "HEAD"]), vault_head);
        assert!(git(detached, &["branch", "--show-current"]).is_empty());
    }
}

#[test]
fn detaches_gitlink_and_preserves_local_repository_and_notes() {
    let fixture = Fixture::new(ConfigMode::Submodule);
    let root = &fixture.root;
    assert!(git(root, &["ls-files", "--stage", "--", "Vault Space"]).starts_with("160000 "));
    let head = git(&root.join("Vault Space"), &["rev-parse", "HEAD"]);
    assert!(fixture.remove().unwrap().submodule);
    assert!(preview(&fixture, &test_git(), "project").unwrap().is_none());
    assert!(git(root, &["ls-files", "--stage", "--", "Vault Space"]).is_empty());
    assert!(!fs::read_to_string(root.join(".gitmodules")).unwrap().contains("custom.name"));
    assert_eq!(git(&root.join("Vault Space"), &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&fixture.directory.join("source"), &["rev-parse", "HEAD"]), head);
    fixture.assert_content();
}

#[test]
fn same_repository_clears_only_the_vault_record() {
    let fixture = Fixture::new(ConfigMode::SameRepo);
    let before = git(&fixture.root, &["ls-files", "--stage"]);
    let mut stale = preview(&fixture, &test_git(), "project").unwrap().unwrap();
    stale.location = "otro".into();
    assert!(execute(&fixture, &test_git(), "project", &stale).is_err());
    assert!(!fixture.remove().unwrap().submodule);
    assert!(preview(&fixture, &test_git(), "project").unwrap().is_none());
    assert_eq!(git(&fixture.root, &["ls-files", "--stage"]), before);
    let json: serde_json::Value = serde_json::from_slice(
        &fs::read(fixture.root.join(".umbrella/config.json")).unwrap(),
    ).unwrap();
    assert_eq!(json["other"], 42);
    fixture.assert_content();
}

#[test]
fn restores_git_metadata_if_configuration_cannot_be_saved() {
    let fixture = Fixture::new(ConfigMode::Submodule);
    let modules = fs::read(fixture.root.join(".gitmodules")).unwrap();
    let index = fs::read(fixture.root.join(".git/index")).unwrap();
    fixture.fail.set(true);
    assert!(fixture.remove().unwrap_err().contains("No se pudo guardar"));
    assert!(preview(&fixture, &test_git(), "project").unwrap().is_some());
    assert_eq!(fs::read(fixture.root.join(".gitmodules")).unwrap(), modules);
    assert_eq!(fs::read(fixture.root.join(".git/index")).unwrap(), index);
    fixture.assert_content();
}

#[test]
fn preserves_a_preexisting_submodule_at_the_vault_root() {
    let fixture = Fixture::new(ConfigMode::Submodule);
    let mut config = project_config::read_vault_configuration(&fixture.root).unwrap().unwrap();
    config.managed_submodule = Some(false);
    project_config::save_vault_configuration(&fixture.root, &config).unwrap();
    let index = git(&fixture.root, &["ls-files", "--stage"]);
    assert!(!fixture.remove().unwrap().submodule);
    assert_eq!(git(&fixture.root, &["ls-files", "--stage"]), index);
    assert!(fs::read_to_string(fixture.root.join(".gitmodules")).unwrap().contains("custom.name"));
    fixture.assert_content();
}

#[test]
fn legacy_nested_vault_uses_the_submodule_without_detaching_it() {
    let fixture = Fixture::new(ConfigMode::Submodule);
    let root = &fixture.root;
    let checkout = root.join("Vault Space");
    let config_file = root.join(".umbrella/config.json");
    let mut config = project_config::read_vault_configuration(root).unwrap().unwrap();
    config.mode = ConfigMode::SameRepo;
    config.managed_submodule = None;
    config.location = "Vault Space/docs/wiki".into();
    project_config::save_vault_configuration(root, &config).unwrap();
    let original_config = fs::read(&config_file).unwrap();
    let view = crate::knowledge_vault::local_vault_view(root).unwrap().unwrap();
    assert!(view.submodule);
    assert_eq!(view.location, "Vault Space/docs/wiki");
    assert!(view.repository_url.is_some());
    assert_eq!(fs::read(&config_file).unwrap(), original_config);

    let remote = fixture.directory.join("remote.git");
    git(&fixture.directory, &["clone", "--bare", "source", "remote.git"]);
    git(&checkout, &["remote", "set-url", "origin", remote.to_str().unwrap()]);
    git(&checkout, &["config", "user.email", "test@example.invalid"]);
    git(&checkout, &["config", "user.name", "Fixture"]);
    fs::create_dir_all(checkout.join("docs/wiki")).unwrap();
    fs::write(checkout.join("docs/wiki/inside.md"), "inside").unwrap();
    git(&checkout, &["add", "tracked.md"]);

    let config = fixture.read(root).unwrap().unwrap();
    git(root, &["config", "user.email", "test@example.invalid"]);
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["commit", "-m", "Register existing submodule"]);
    let specs_remote = fixture.directory.join("specs.git");
    git(&fixture.directory, &["clone", "--bare", "project", "specs.git"]);
    git(root, &["remote", "add", "origin", specs_remote.to_str().unwrap()]);
    let gitlink = git(root, &["ls-files", "--stage"]);
    let gitmodules = fs::read(root.join(".gitmodules")).unwrap();
    crate::knowledge_vault::application::usecases::commit_vault::execute(
        &crate::knowledge_vault::test_feed_git(), root, &config, "Notas", true, false,
    ).unwrap();
    assert_eq!(git(&remote, &["show", "HEAD:docs/wiki/inside.md"]), "inside");
    assert_eq!(git(&remote, &["show", "HEAD:tracked.md"]), "original");
    assert_eq!(git(&checkout, &["diff", "--cached", "--name-only"]), "tracked.md\n");
    assert_eq!(fs::read(&config_file).unwrap(), original_config);
    assert_eq!(git(root, &["ls-files", "--stage"]), gitlink);
    crate::knowledge_vault::application::usecases::commit_vault::execute(
        &crate::knowledge_vault::test_feed_git(), root, &config, "Notas", true, true,
    ).unwrap();
    let published_pointer = git(root, &["ls-files", "--stage"]);
    assert_ne!(published_pointer, gitlink);
    assert!(git(&specs_remote, &["ls-tree", "HEAD", "Vault Space"])
        .contains(git(&checkout, &["rev-parse", "HEAD"]).trim()));
    assert!(!fixture.remove().unwrap().submodule);
    assert_eq!(git(root, &["ls-files", "--stage"]), published_pointer);
    assert_eq!(fs::read(root.join(".gitmodules")).unwrap(), gitmodules);
    assert!(checkout.join("docs/wiki/inside.md").is_file());
    fixture.assert_content();
}

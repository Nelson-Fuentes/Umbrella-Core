use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use super::*;
use crate::knowledge_vault::domain::entities::{VaultMode, VaultOrigin};

struct Repo(PathBuf);
impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn git(path: &Path, args: &[&str]) {
    assert!(
        Command::new("git")
            .current_dir(path)
            .args(args)
            .output()
            .unwrap()
            .status
            .success()
    );
}

fn rules() -> RulesView {
    RulesView {
        content: "# Reglas propias".into(),
        path: "REGLAS.md".into(),
        is_default: false,
        reviewed: false,
        draft: false,
    }
}

#[test]
fn feed_limits_sources_and_warns_about_local_changes() {
    let root = Repo(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    fs::create_dir_all(root.0.join("specs/001")).unwrap();
    fs::create_dir(root.0.join("Vault")).unwrap();
    fs::write(root.0.join("specs/001/spec.md"), "# Una especificación").unwrap();
    fs::write(root.0.join("Vault/note.md"), "---\nstatus: draft\n---\n").unwrap();
    git(&root.0, &["init"]);
    git(&root.0, &["add", "."]);
    let config = VaultConfig {
        managed_submodule: None,
        mode: VaultMode::SameRepo,
        origin: VaultOrigin::Existing,
        location: "Vault".into(),
        rules_path: None,
        estructura_detectada: None,
    };
    let adapter = crate::knowledge_vault::test_feed_git();
    let preview = prepare(&adapter, &root.0, &config, &rules()).unwrap();
    assert_eq!(preview.areas, [("specs/001".into(), 1)]);
    assert!(
        preview
            .warnings
            .iter()
            .any(|warning| warning.contains("cambios locales"))
    );
    let scope = VaultScope::new(&config);
    let initial = prompt(&root.0.join("Vault"), &scope, &config, &rules(), &preview).unwrap();
    assert!(initial.contains("Reutiliza la ruta existente"));
    assert!(initial.contains("campo `status` con el valor pendiente `draft`"));
    assert!(initial.contains("solo tenga `estado`"));
    let custom = RulesView {
        content: "- Campos obligatorios: `tipo` y `revision` (`borrador` | `aprobado`).".into(),
        ..rules()
    };
    let custom_prompt = prompt(&root.0.join("Vault"), &scope, &config, &custom, &preview).unwrap();
    assert!(custom_prompt.contains("campo `revision` con el valor pendiente `borrador`"));
    assert!(custom_prompt.contains("valor aprobado es `aprobado`"));
    assert!(initial.contains("Reglas propias"));
    assert!(initial.contains("Espera confirmación"));
    let repeated = prepare(&adapter, &root.0, &config, &rules()).unwrap();
    assert_eq!(repeated.areas, preview.areas);
    assert_eq!(fs::read_dir(root.0.join("Vault")).unwrap().count(), 1);
    assert!(confirm(&preview, &preview.revision, false).is_err());
    confirm(&repeated, &preview.revision, true).unwrap();

    let mut changed = config.clone();
    changed.rules_path = Some("OtherRules.md".into());
    let after = prepare(&adapter, &root.0, &changed, &rules()).unwrap();
    assert!(confirm(&after, &preview.revision, true).is_err());
    assert!(root.0.join("Vault/note.md").is_file());
}

#[test]
fn unavailable_vault_reports_write_error() {
    let git = crate::knowledge_vault::test_feed_git();
    let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    assert!(
        git.check_write(&path)
            .unwrap_err()
            .starts_with("no_write_permission")
    );
}

#[test]
fn invalid_rules_are_reported_instead_of_silently_using_defaults() {
    use crate::knowledge_vault::domain::ports::RulesFiles;

    let root = Repo(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    fs::create_dir(&root.0).unwrap();
    fs::write(root.0.join("REGLAS.md"), "---\nstatus: [\n---\n").unwrap();
    assert!(
        crate::knowledge_vault::test_fs()
            .read_rules(&root.0, Path::new("REGLAS.md"))
            .is_err()
    );
}

#[test]
fn git_only_publishes_vault_changes_and_warns_when_upstream_advanced() {
    let root = Repo(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    let repo = root.0.join("specs");
    let remote = root.0.join("remote.git");
    fs::create_dir_all(repo.join("Vault")).unwrap();
    fs::create_dir(&remote).unwrap();
    git(&repo, &["init", "-b", "main"]);
    git(&remote, &["init", "--bare", "-b", "main"]);
    git(&repo, &["config", "user.email", "test@example.org"]);
    git(&repo, &["config", "user.name", "Vault Test"]);
    git(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    fs::write(repo.join("spec.md"), "original").unwrap();
    fs::write(repo.join("Vault/note.md"), "---\nstatus: draft\n---\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "Initial"]);
    git(&repo, &["push", "-u", "origin", "main"]);
    fs::write(repo.join("spec.md"), "staged spec update").unwrap();
    git(&repo, &["add", "spec.md"]);
    fs::write(repo.join("Vault/note.md"), "---\nstatus: approved\n---\n").unwrap();

    let adapter = crate::knowledge_vault::test_feed_git();
    let config = VaultConfig {
        managed_submodule: None,
        mode: VaultMode::SameRepo,
        location: "Vault".into(),
        origin: VaultOrigin::Existing,
        rules_path: None,
        estructura_detectada: None,
    };
    use crate::knowledge_vault::application::usecases::commit_vault::execute;
    assert!(execute(&adapter, &repo, &config, "Vault", false, false).is_err());
    assert!(adapter.pending(&repo, Path::new("Vault")).unwrap());
    execute(&adapter, &repo, &config, "Vault", true, false).unwrap();
    assert!(!adapter.pending(&repo, Path::new("Vault")).unwrap());
    assert!(adapter.pending(&repo, Path::new("spec.md")).unwrap());
    let output = Command::new("git")
        .current_dir(&remote)
        .args(["show", "main:spec.md"])
        .output()
        .unwrap();
    assert_eq!(output.stdout, b"original");

    git(&repo, &["commit", "-m", "Other team"]);
    git(&repo, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(&repo, &["update-ref", "refs/heads/main", "HEAD^"]);
    let preview = prepare(&adapter, &repo, &config, &rules()).unwrap();
    assert!(
        preview
            .warnings
            .iter()
            .any(|warning| warning.contains("Otro equipo"))
    );
}

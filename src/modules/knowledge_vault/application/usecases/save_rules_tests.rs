use std::{
    fs,
    path::{Path, PathBuf},
};

use super::*;
use crate::knowledge_vault::{
    domain::entities::{VaultConfig, VaultMode, VaultOrigin},
    test_fs,
};

struct VaultFixture(PathBuf);

impl VaultFixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}

impl Drop for VaultFixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

impl VaultConfigRepository for VaultFixture {
    fn project_root(&self, _: &str) -> Result<PathBuf, String> {
        Ok(self.0.clone())
    }

    fn read(&self, _: &Path) -> Result<Option<VaultConfig>, String> {
        Ok(Some(VaultConfig {
            managed_submodule: None,
            mode: VaultMode::SameRepo,
            location: ".".into(),
            origin: VaultOrigin::Existing,
            rules_path: None,
            estructura_detectada: None,
        }))
    }

    fn save(&self, _: &Path, _: &VaultConfig) -> Result<(), String> {
        unreachable!("Las reglas viven en el Vault")
    }
}

#[test]
fn reviewed_rules_stay_intact_until_confirmed_and_reject_stale_proposals() {
    let disk = test_fs();
    let vault = VaultFixture::new();
    let path = vault.0.join(DEFAULT_PATH);
    let original = "---\nrevisado: true\n---\n# Reglas actuales\n";
    let proposed = "---\nrevisado: true\n---\n# Reglas nuevas\n";
    fs::write(&path, original).unwrap();
    let expected = read(&vault, &disk, "project").unwrap().unwrap();
    assert!(expected.reviewed);
    for (approved, confirmed) in [(false, true), (true, false)] {
        assert!(
            save(
                &vault, &disk, "project", &expected, proposed, approved, confirmed
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }
    fs::write(&path, format!("{original}Edición externa\n")).unwrap();
    assert!(save(&vault, &disk, "project", &expected, proposed, true, true).is_err());
    let expected = read(&vault, &disk, "project").unwrap().unwrap();
    save(&vault, &disk, "project", &expected, proposed, true, true).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), proposed);
}

#[test]
fn defaults_do_not_write_and_drafts_are_promoted_only_on_approval() {
    let disk = test_fs();
    let vault = VaultFixture::new();
    let path = vault.0.join(DEFAULT_PATH);
    let fallback = read(&vault, &disk, "project").unwrap().unwrap();
    assert!(fallback.is_default);
    assert!(!path.exists());
    let draft = "---\r\nestado: 'draft' # conservar\r\nrevisado: false\r\n...\r\n# Propuesta\r\n";
    fs::write(&path, draft).unwrap();
    let expected = read(&vault, &disk, "project").unwrap().unwrap();
    assert!(expected.draft);
    assert!(save(&vault, &disk, "project", &expected, draft, false, false).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), draft);
    let saved = save(&vault, &disk, "project", &expected, draft, true, false).unwrap();
    assert!(!saved.draft);
    assert_eq!(
        saved.content,
        draft.replace("'draft'", "'approved'")
    );
}

#[test]
fn root_vault_keeps_repository_agent_instructions_separate_from_structure_rules() {
    let disk = test_fs();
    let vault = VaultFixture::new();
    fs::write(vault.0.join("AGENTS.md"), "# Instrucciones del proyecto").unwrap();
    assert!(
        read(&vault, &disk, "project")
            .unwrap()
            .unwrap()
            .is_default
    );

    fs::create_dir(vault.0.join("00_Schema")).unwrap();
    let existing = "# Organización del Vault";
    fs::write(vault.0.join("00_Schema/LLM_WIKI_SCHEMA.md"), existing).unwrap();
    let rules = read(&vault, &disk, "project").unwrap().unwrap();
    assert_eq!(rules.content, existing);
    assert!(!rules.is_default);
}

#[cfg(unix)]
#[test]
fn missing_rules_cannot_be_created_through_an_external_symlink() {
    let disk = test_fs();
    let vault = VaultFixture::new();
    let external = VaultFixture::new();
    std::os::unix::fs::symlink(&external.0, vault.0.join("00_Schema")).unwrap();
    let path = Path::new("00_Schema/LLM_WIKI_SCHEMA.md");
    assert!(disk.save_rules(&vault.0, path, "# Reglas").is_err());
    assert!(!external.0.join(path.file_name().unwrap()).exists());
}

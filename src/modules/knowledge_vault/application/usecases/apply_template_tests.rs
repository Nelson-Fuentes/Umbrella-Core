use std::{
    cell::{Cell, RefCell},
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use super::super::link_vault::{LinkSource, execute};
use crate::knowledge_vault::domain::{
    entities::{VaultConfig, VaultOrigin},
    ports::{GitPort, VaultConfigRepository},
};
use crate::knowledge_vault::{test_fs, test_template};

struct Fixture {
    root: PathBuf,
    config: RefCell<Option<VaultConfig>>,
    online: Cell<bool>,
    fail_save: bool,
    downloads: Cell<usize>,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let fixture = Self {
            root,
            config: RefCell::new(None),
            online: Cell::new(true),
            fail_save: false,
            downloads: Cell::new(0),
        };
        let template = fixture.root.join("template");
        fs::create_dir_all(template.join(".git")).unwrap();
        fs::create_dir_all(template.join(".obsidian")).unwrap();
        fs::create_dir(fixture.root.join("project")).unwrap();
        fs::write(template.join(".obsidian/app.json"), b"{ }\n").unwrap();
        fs::write(template.join("README.md"), b"# Fixture\r\n").unwrap();
        fixture
    }

    fn link(&self, use_template: bool) -> Result<(), String> {
        execute(
            self,
            self,
            &test_fs(),
            "project",
            LinkSource::New {
                use_template,
                template: &test_template(self),
            },
            Path::new("docs/vault"),
        )
        .map(|_| ())
    }

    fn destination(&self) -> PathBuf {
        self.root.join("project/docs/vault")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl VaultConfigRepository for Fixture {
    fn project_root(&self, _: &str) -> Result<PathBuf, String> {
        Ok(self.root.join("project"))
    }

    fn read(&self, _: &Path) -> Result<Option<VaultConfig>, String> {
        Ok(self.config.borrow().clone())
    }

    fn save(&self, _: &Path, config: &VaultConfig) -> Result<(), String> {
        if self.fail_save {
            return Err("Fallo de persistencia simulado.".into());
        }
        self.config.replace(Some(config.clone()));
        Ok(())
    }
}

impl GitPort for Fixture {
    fn registered_submodule(
        &self,
        _: &Path,
        _: &Path,
    ) -> Result<Option<crate::knowledge_vault::domain::ports::RegisteredSubmodule>, String> {
        Ok(None)
    }

    fn preview_repository(
        &self,
        url: &str,
        _: &AtomicBool,
        inspect: &mut dyn FnMut(&Path) -> Result<(), String>,
    ) -> Result<(), String> {
        assert_eq!(url, "https://github.com/joshpocock/karpathy-obsidian-vault.git");
        self.downloads.set(self.downloads.get() + 1);
        if !self.online.get() {
            return Err("Sin conexión.".into());
        }
        inspect(&self.root.join("template"))
    }

    fn is_project_repository(&self, _: &Path, _: &str) -> Result<bool, String> {
        panic!("La creación en el mismo repositorio no consulta remotos");
    }

    fn add_submodule(
        &self, _: &Path, _: &str, _: &Path, _: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<(), String> {
        panic!("La creación en el mismo repositorio no agrega submódulos");
    }
}

#[test]
fn copies_the_template_unchanged_and_persists_the_origin() {
    let fixture = Fixture::new();
    fs::create_dir_all(fixture.destination()).unwrap();
    fixture.link(true).unwrap();
    let vault = fixture.destination();
    assert_eq!(fs::read(vault.join("README.md")).unwrap(), b"# Fixture\r\n");
    assert_eq!(fs::read(vault.join(".obsidian/app.json")).unwrap(), b"{ }\n");
    assert_eq!(fs::read_dir(vault).unwrap().count(), 2);
    assert_eq!(fixture.config.borrow().as_ref().unwrap().origin, VaultOrigin::NewTemplate);
}

#[test]
fn unavailable_template_leaves_the_project_intact_and_can_be_retried() {
    let fixture = Fixture::new();
    fixture.online.set(false);
    assert!(fixture.link(true).unwrap_err().starts_with("template_unavailable:"));
    assert_eq!(fs::read_dir(fixture.root.join("project")).unwrap().count(), 0);
    assert!(fixture.config.borrow().is_none());
    fixture.online.set(true);
    fixture.link(true).unwrap();
    assert_eq!(fixture.downloads.get(), 2);
}

#[test]
fn continuing_without_template_creates_only_obsidian_settings() {
    let fixture = Fixture::new();
    fixture.online.set(false);
    assert!(fixture.link(true).is_err());
    fixture.link(false).unwrap();
    let vault = fixture.destination();
    assert_eq!(fs::read_dir(&vault).unwrap().count(), 1);
    assert_eq!(fs::read(vault.join(".obsidian/app.json")).unwrap(), b"{}\n");
    assert_eq!(fixture.config.borrow().as_ref().unwrap().origin, VaultOrigin::NewEmpty);
    assert_eq!(fixture.downloads.get(), 1);
}

#[test]
fn a_nonempty_destination_is_never_modified() {
    let fixture = Fixture::new();
    let vault = fixture.destination();
    fs::create_dir_all(&vault).unwrap();
    fs::write(vault.join("README.md"), b"User data").unwrap();
    assert!(fixture.link(true).is_err());
    assert_eq!(fs::read(vault.join("README.md")).unwrap(), b"User data");
    assert!(fixture.config.borrow().is_none());
    assert_eq!(fixture.downloads.get(), 0);
}

#[test]
fn persistence_failure_restores_the_preexisting_empty_folder() {
    let mut fixture = Fixture::new();
    fixture.fail_save = true;
    let vault = fixture.destination();
    fs::create_dir_all(&vault).unwrap();
    assert!(fixture.link(true).is_err());
    assert_eq!(fs::read_dir(vault).unwrap().count(), 0);
    assert!(fixture.config.borrow().is_none());
}

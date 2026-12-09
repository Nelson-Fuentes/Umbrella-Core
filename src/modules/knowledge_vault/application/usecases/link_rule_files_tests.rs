use std::{fs, path::PathBuf};

use super::*;
use crate::knowledge_vault::application::usecases::propose_rules_merge::{AGENTS, DEFAULT};
use crate::knowledge_vault::test_symlink;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&root).unwrap();
        fs::write(root.join(AGENTS), "Reglas existentes A\n").unwrap();
        fs::write(root.join(CLAUDE), "Reglas existentes B\n").unwrap();
        Self(root)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
#[cfg(unix)]
fn preserves_distinct_contents_and_shares_edits_after_approval() {
    let Fixture(ref root) = Fixture::new();
    let disk = test_symlink();
    let merge = propose(&disk, root).unwrap();
    assert!(merge.diverged);
    assert!(merge.proposed.contains("Reglas existentes A\n"));
    assert!(merge.proposed.contains("Reglas existentes B\n"));
    assert!(link(&disk, root, &merge.files, &merge.proposed, false, false).is_err());
    assert!(link(&disk, root, &merge.files, DEFAULT, true, false).is_err());
    assert_eq!(propose(&disk, root).unwrap(), merge);
    assert_eq!(
        link(&disk, root, &merge.files, &merge.proposed, true, false).unwrap(),
        LinkOutcome::Linked
    );
    assert_eq!(fs::read_link(root.join(CLAUDE)).unwrap(), Path::new(AGENTS));
    assert_eq!(
        fs::read_to_string(root.join(CLAUDE)).unwrap(),
        merge.proposed
    );
    let approved = propose(&disk, root).unwrap();
    assert_eq!(approved.proposed, merge.proposed);
    link(&disk, root, &approved.files, "Reglas editadas", true, false).unwrap();
    assert_eq!(
        fs::read_to_string(root.join(CLAUDE)).unwrap(),
        format!("{APPROVED_MARKER}Reglas editadas"),
    );
    fs::write(root.join(CLAUDE), "Edición").unwrap();
    assert_eq!(fs::read_to_string(root.join(AGENTS)).unwrap(), "Edición");
}

#[test]
#[cfg(unix)]
fn preserves_reverse_links_and_refuses_foreign_destinations() {
    let Fixture(ref root) = Fixture::new();
    let disk = test_symlink();
    fs::remove_file(root.join(AGENTS)).unwrap();
    disk.link_file(Path::new(CLAUDE), &root.join(AGENTS))
        .unwrap();
    let merge = propose(&disk, root).unwrap();
    assert_eq!(merge.primary, CLAUDE);
    link(&disk, root, &merge.files, &merge.proposed, true, false).unwrap();
    assert_eq!(fs::read_link(root.join(AGENTS)).unwrap(), Path::new(CLAUDE));
    fs::remove_file(root.join(AGENTS)).unwrap();
    disk.link_file(Path::new("otro.md"), &root.join(AGENTS))
        .unwrap();
    assert!(propose(&disk, root).is_err());
    assert_eq!(
        fs::read_link(root.join(AGENTS)).unwrap(),
        Path::new("otro.md")
    );
    assert_eq!(
        fs::read_to_string(root.join(CLAUDE)).unwrap(),
        merge.proposed
    );
}

struct Unsupported;

impl SymlinkPort for Unsupported {
    fn link_file(&self, _: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    fn inspect(&self, path: &Path) -> io::Result<RuleFile> {
        test_symlink().inspect(path)
    }
    fn replace(&self, path: &Path, temporary: &Path) -> io::Result<()> {
        test_symlink().replace(path, temporary)
    }
    fn write(&self, path: &Path, content: &str) -> io::Result<()> {
        test_symlink().write(path, content)
    }
    fn remove(&self, path: &Path) -> io::Result<()> {
        test_symlink().remove(path)
    }
}

#[test]
fn synchronizes_only_after_fallback_consent_and_reports_later_divergence() {
    let Fixture(ref root) = Fixture::new();
    fs::write(root.join(CLAUDE), "@AGENTS.md").unwrap();
    let merge = propose(&Unsupported, root).unwrap();
    assert_eq!(merge.existing[1], None);
    assert_eq!(
        link(
            &Unsupported,
            root,
            &merge.files,
            &merge.proposed,
            true,
            false
        )
        .unwrap(),
        LinkOutcome::SymlinkUnsupported
    );
    assert_eq!(propose(&Unsupported, root).unwrap(), merge);
    assert_eq!(
        link(
            &Unsupported,
            root,
            &merge.files,
            &merge.proposed,
            true,
            true
        )
        .unwrap(),
        LinkOutcome::Synchronized
    );
    for name in [AGENTS, CLAUDE] {
        assert_eq!(fs::read_to_string(root.join(name)).unwrap(), merge.proposed);
    }
    fs::write(root.join(CLAUDE), "Edición externa").unwrap();
    assert!(
        link(
            &Unsupported,
            root,
            &merge.files,
            &merge.proposed,
            true,
            true
        )
        .is_err()
    );
    assert!(propose(&Unsupported, root).unwrap().diverged);
}

#[test]
fn preserves_a_plain_filename_as_existing_content() {
    let Fixture(ref root) = Fixture::new();
    fs::write(root.join(CLAUDE), AGENTS).unwrap();
    let merge = propose(&Unsupported, root).unwrap();
    assert_eq!(merge.existing[1].as_deref(), Some(AGENTS));
    assert!(merge.diverged);
    assert!(link(&Unsupported, root, &merge.files, DEFAULT, true, true).is_err());
}

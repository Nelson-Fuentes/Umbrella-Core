use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use super::{VaultScope, execute};
use crate::knowledge_vault::application::usecases::{list_notes, undo_last_approval};

struct Vault(PathBuf);
impl Drop for Vault {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn approves_fifty_notes_and_undoes_only_unchanged_notes() {
    let vault = Vault(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    fs::create_dir(&vault.0).unwrap();
    let note = "\u{feff}---\r\ntítulo: 'Una nota' # mantener\r\nestado: 'draft' # revisar\r\nrevisado: false\r\n...\r\n# Nota\r\n";
    let ids: Vec<PathBuf> = (0..50).map(|i| format!("{i}.md").into()).collect();
    for path in &ids {
        fs::write(vault.0.join(path), note).unwrap();
    }
    let files = crate::knowledge_vault::test_note_files();
    let scope = VaultScope {
        location: "Vault".into(),
        owned: Default::default(),
    };
    let start = Instant::now();
    let drafts = list_notes::execute(
        &files,
        &vault.0,
        &scope,
        Some(super::NoteStatus::Draft),
        None,
    )
    .unwrap();
    assert_eq!(drafts.len(), 50);
    assert!(drafts.iter().all(|draft| draft.title == "Nota"));
    assert!(
        list_notes::execute(
            &files,
            &vault.0,
            &scope,
            Some(super::NoteStatus::Approved),
            None,
        )
        .unwrap()
        .is_empty()
    );
    let (result, journal) = execute(&files, &vault.0, &scope, &ids, false).unwrap();
    assert_eq!(result.count, 50);
    assert_eq!(
        fs::read_to_string(vault.0.join(&ids[0])).unwrap(),
        note.replace("'draft'", "'approved'"),
    );
    assert!(start.elapsed() < Duration::from_secs(15));
    assert_eq!(
        list_notes::execute(
            &files,
            &vault.0,
            &scope,
            Some(super::NoteStatus::Approved),
            None
        )
        .unwrap()
        .len(),
        50
    );
    let edited = vault.0.join(&ids[0]);
    fs::write(&edited, "---\nstatus: approved\n---\nEditada\n").unwrap();
    let undone = undo_last_approval::execute(&files, &vault.0, journal);
    assert_eq!(undone.count, 49);
    assert_eq!(undone.skipped, [Path::new("0.md")]);
    assert!(fs::read_to_string(edited).unwrap().contains("Editada"));
    for path in &ids[1..] {
        assert_eq!(fs::read_to_string(vault.0.join(path)).unwrap(), note);
    }
}

#[test]
fn edits_only_the_configured_field_and_restores_it_on_undo() {
    use crate::knowledge_vault::{
        NoteWorkflow, application::usecases::session_draft_notes,
        test_note_files_with,
    };
    let vault = Vault(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    fs::create_dir(&vault.0).unwrap();
    let note = "{titulo: 'á', estado: \"approved\", status: draft, revision: 'borrador'}";
    let original = format!("---\n{note}\n---\n# Texto\n");
    let id = PathBuf::from("nota.md");
    let target = vault.0.join(&id);
    fs::write(&target, &original).unwrap();
    let files = test_note_files_with(NoteWorkflow {
        field: "revision".into(),
        pending: "borrador".into(),
        approved: "aprobado".into(),
        source: Some("REGLAS.md".into()),
    });
    let scope = VaultScope { location: "Vault".into(), owned: Default::default() };
    assert_eq!(list_notes::execute(&files, &vault.0, &scope, Some(super::NoteStatus::Draft), None).unwrap().len(), 1);
    assert_eq!(session_draft_notes::execute(&files, &vault.0, &scope, &["Vault/nota.md".into()]).len(), 1);
    let (result, journal) = execute(&files, &vault.0, &scope, &[id], false).unwrap();
    assert_eq!(result.count, 1);
    assert_eq!(fs::read_to_string(&target).unwrap(), original.replace("'borrador'", "'aprobado'"));
    assert!(session_draft_notes::execute(&files, &vault.0, &scope, &["Vault/nota.md".into()]).is_empty());
    assert_eq!(undo_last_approval::execute(&files, &vault.0, journal).count, 1);
    assert_eq!(fs::read_to_string(&target).unwrap(), original);
}

#[test]
fn requires_confirmation_before_changing_any_reviewed_note() {
    let vault = Vault(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    fs::create_dir(&vault.0).unwrap();
    let draft = "---\nstatus: draft\n---\n";
    fs::write(vault.0.join("a.md"), draft).unwrap();
    fs::write(
        vault.0.join("b.md"),
        "---\nstatus: draft\nrevisado: true\n---\n",
    )
    .unwrap();
    let files = crate::knowledge_vault::test_note_files();
    let scope = VaultScope {
        location: "Vault".into(),
        owned: Default::default(),
    };
    let ids = ["a.md".into(), "b.md".into()];
    assert!(execute(&files, &vault.0, &scope, &ids, false).is_err());
    assert_eq!(fs::read_to_string(vault.0.join("a.md")).unwrap(), draft);
    assert_eq!(
        execute(&files, &vault.0, &scope, &ids, true)
            .unwrap()
            .0
            .count,
        2
    );
}

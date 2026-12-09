use super::*;
use std::{fs, process::Command};

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn records_new_modified_deleted_large_and_binary_files() {
    let fixture = Fixture(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    let root = fixture.0.join("repo");
    let data = fixture.0.join("data");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&data).unwrap();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root)
            .status()
            .unwrap()
            .success()
    );
    fs::write(root.join("preexisting.md"), "my own edit\n").unwrap();
    fs::write(root.join("modified.md"), "mine\nkeep\n").unwrap();
    fs::write(root.join("deleted.md"), "gone\n").unwrap();
    assert!(
        Command::new("git")
            .args(["add", "--", "modified.md", "deleted.md"])
            .current_dir(&root)
            .status()
            .unwrap()
            .success()
    );

    let service = ChatService::open(&data).unwrap();
    let id = service.create_session("project").unwrap().id;
    let repository = service.repository.clone();
    let mut tracking = TurnChanges::start(repository, &id, "turn1", &root)
        .await
        .unwrap();
    fs::write(root.join("new.md"), "---\nestado: draft\n---\nhello\n").unwrap();
    fs::write(root.join("modified.md"), "agent\nkeep\n").unwrap();
    fs::remove_file(root.join("deleted.md")).unwrap();
    fs::write(root.join("binary.dat"), [0, 1, 2, 255]).unwrap();
    fs::write(root.join("large.md"), "á\n".repeat(LARGE as usize)).unwrap();
    fs::write(root.join("transient.md"), "existed\n").unwrap();
    assert!(tracking.refresh(true).await);
    fs::remove_file(root.join("transient.md")).unwrap();
    assert!(tracking.refresh(true).await);
    drop(tracking);

    let reopened = ChatService::open(&data).unwrap();
    let changes = reopened.list_session_changes("project", &id).unwrap();
    let get = |path| changes.iter().find(|change| change.path == path).unwrap();
    assert_eq!(changes.len(), 6);
    assert_eq!((get("new.md").state, get("new.md").markdown), ("new", true));
    assert_eq!(
        (
            get("modified.md").state,
            get("modified.md").added,
            get("modified.md").removed
        ),
        ("modified", Some(1), Some(1))
    );
    assert_eq!(get("deleted.md").state, "deleted");
    assert_eq!(get("transient.md").state, "deleted");
    assert_eq!(get("large.md").added, Some(LARGE as usize));
    let split = reopened
        .get_change_diff("project", &id, "modified.md", true, 0)
        .unwrap();
    assert_eq!(split.split[0].0.as_ref().unwrap().text, "mine");
    assert_eq!(split.split[0].1.as_ref().unwrap().text, "agent");
    let inline = reopened
        .get_change_diff("project", &id, "modified.md", false, 0)
        .unwrap();
    assert_eq!(
        inline
            .inline
            .iter()
            .map(|line| line.kind)
            .collect::<Vec<_>>(),
        ["removed", "added", "context"]
    );
    assert!(
        reopened
            .get_preview("project", &id, "binary.dat", 0)
            .unwrap()
            .text
            .is_none()
    );
    let large = reopened.get_preview("project", &id, "large.md", 1).unwrap();
    assert_eq!(large.next_chunk, Some(2));
    assert!(large.text.unwrap().len() <= CHUNK as usize + 3);
    let paged = reopened
        .get_change_diff("project", &id, "large.md", false, 1)
        .unwrap();
    assert_eq!(paged.inline.len(), ROWS_PER_PAGE);
    assert_eq!(paged.inline[0].new_line, Some(ROWS_PER_PAGE + 1));
    assert!(reopened.get_preview("other", &id, "new.md", 0).is_err());

    reopened.delete_session("project", &id).await.unwrap();
    assert_eq!(
        fs::read_dir(data.join("chat-snapshots")).unwrap().count(),
        0
    );
    assert!(
        ChatService::open(&data)
            .unwrap()
            .repository
            .changes(&id)
            .unwrap()
            .is_empty()
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn observes_a_file_created_and_deleted_between_snapshots() {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let _cleanup = Fixture(root.clone());
    let repo = root.join("repo");
    let data = root.join("data");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&data).unwrap();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&repo)
            .status()
            .unwrap()
            .success()
    );
    fs::write(repo.join(".gitignore"), "*.tmp\n").unwrap();
    let service = ChatService::open(&data).unwrap();
    let id = service.create_session("project").unwrap().id;
    let mut tracking = TurnChanges::start(service.repository.clone(), &id, "turn1", &repo)
        .await
        .unwrap();
    assert!(tracking.observer.is_some());
    for name in ["created.md", "ignored.tmp"] {
        fs::write(repo.join(name), "temporary").unwrap();
        fs::remove_file(repo.join(name)).unwrap();
    }
    for _ in 0..150 {
        if tracking.refresh(false).await {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let changes = service.list_session_changes("project", &id).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(
        (&*changes[0].path, changes[0].state),
        ("created.md", "deleted")
    );
    let preview = service
        .get_preview("project", &id, "created.md", 0)
        .unwrap();
    assert!(preview.text.is_none());
    assert!(preview.reason.is_some());
}

#[tokio::test]
async fn dirty_refreshes_wait_a_second_and_forced_refresh_sees_later_edits() {
    use crate::modules::agent_chat::domain::session_changes::ObservedChanges;

    struct DirtyOnce(bool);
    impl ChangeObservation for DirtyOnce {
        fn drain(&mut self) -> ObservedChanges {
            ObservedChanges { dirty: std::mem::take(&mut self.0), transient: Vec::new() }
        }
    }

    let fixture = Fixture(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    let repo = fixture.0.join("repo");
    let data = fixture.0.join("data");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&data).unwrap();
    assert!(Command::new("git").args(["init", "-q"]).current_dir(&repo).status().unwrap().success());
    let service = ChatService::open(&data).unwrap();
    let id = service.create_session("project").unwrap().id;
    let mut tracking = TurnChanges::start(service.repository.clone(), &id, "turn", &repo).await.unwrap();
    tracking.observer = Some(Box::new(DirtyOnce(true)));
    fs::write(repo.join("note.md"), "first version\n").unwrap();
    assert!(!tracking.refresh(false).await);
    assert!(tracking.pending.is_none());
    tracking.last_scan -= SCAN_INTERVAL;
    assert!(!tracking.refresh(false).await);
    assert!(tracking.pending.is_some());
    assert!(tracking.finish_scan(false).await);

    fs::write(repo.join("note.md"), "final version\n").unwrap();
    assert!(tracking.refresh(true).await);
    assert_eq!(
        service.get_preview("project", &id, "note.md", 0).unwrap().text.as_deref(),
        Some("final version\n")
    );
}

#[tokio::test]
async fn segmented_diff_numbers_lines_from_each_versions_own_prefix() {
    let fixture = Fixture(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    let repo = fixture.0.join("repo");
    let data = fixture.0.join("data");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&data).unwrap();
    assert!(Command::new("git").args(["init", "-q"]).current_dir(&repo).status().unwrap().success());
    let path = repo.join("large.md");
    let tail = "z".repeat(DIFF_LIMIT as usize);
    fs::write(&path, format!("{}old\ncommon\n{tail}", "a\n".repeat(CHUNK as usize / 2))).unwrap();
    let service = ChatService::open(&data).unwrap();
    let id = service.create_session("project").unwrap().id;
    let mut tracking = TurnChanges::start(service.repository.clone(), &id, "turn", &repo).await.unwrap();
    fs::write(&path, format!("{}new\ncommon\n{tail}", "bbb\n".repeat(CHUNK as usize / 4))).unwrap();
    assert!(tracking.refresh(true).await);

    let inline = service.get_change_diff("project", &id, "large.md", false, 1).unwrap();
    let removed = &inline.inline[0];
    let added = &inline.inline[1];
    assert_eq!((removed.text.as_str(), removed.old_line), ("old", Some(CHUNK as usize / 2 + 1)));
    assert_eq!((added.text.as_str(), added.new_line), ("new", Some(CHUNK as usize / 4 + 1)));
    let split = service.get_change_diff("project", &id, "large.md", true, 1).unwrap();
    let context = split.split[1].0.as_ref().unwrap();
    assert_eq!(context.text, "common");
    assert_eq!(context.old_line, Some(CHUNK as usize / 2 + 2));
    assert_eq!(context.new_line, Some(CHUNK as usize / 4 + 2));
}

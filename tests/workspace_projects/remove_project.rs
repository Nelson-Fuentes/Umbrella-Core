use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use time::OffsetDateTime;

use crate::shared_kernel::ProjectId;
use crate::workspace::{
    domain::{
        entities::project::{Project, ProjectVisibility},
        enums::{availability::Availability, project_status::ProjectStatus},
        ports::github_projects_port::{GithubProject, GithubProjectsPort},
        repositories::project_repository::{ProjectFailureKind, ProjectPage, ProjectRepository},
        value_objects::config_item::UmbrellaProjectConfigItem,
    },
    infrastructure::repositories::{
        github_project_repository::GithubProjectRepository,
        sqlite_projects_registry_repository::SqliteProjectsRegistryRepository,
    },
};

#[derive(Default)]
struct GithubCalls {
    resolves: usize,
    reads: usize,
    applications: Vec<Vec<UmbrellaProjectConfigItem>>,
}

struct TestGithub {
    project: Project,
    calls: Arc<Mutex<GithubCalls>>,
}

#[async_trait]
impl GithubProjectsPort for TestGithub {
    async fn list(
        &self,
        _: Option<&str>,
        _: Option<&str>,
    ) -> Result<ProjectPage, ProjectFailureKind> {
        Ok(ProjectPage {
            items: vec![self.project.clone()],
            next_cursor: None,
            has_more: false,
        })
    }

    async fn resolve(&self, id: &ProjectId) -> Result<Option<GithubProject>, ProjectFailureKind> {
        self.calls.lock().unwrap().resolves += 1;
        Ok((id == &self.project.node_id).then(|| GithubProject {
            project: self.project.clone(),
            can_administer: true,
        }))
    }

    async fn create(&self, _: &str, _: &str) -> Result<Project, ProjectFailureKind> {
        panic!("el flujo de quitar y reagregar no debe crear proyectos")
    }

    async fn read_configuration(
        &self,
        _: &ProjectId,
    ) -> Result<Vec<UmbrellaProjectConfigItem>, ProjectFailureKind> {
        self.calls.lock().unwrap().reads += 1;
        Ok(UmbrellaProjectConfigItem::mock_checklist(false))
    }

    async fn apply_configuration(
        &self,
        _: &ProjectId,
        items: &[UmbrellaProjectConfigItem],
    ) -> Result<(), ProjectFailureKind> {
        self.calls.lock().unwrap().applications.push(items.to_vec());
        Ok(())
    }
}

#[tokio::test]
async fn removal_is_local_atomic_and_repeatable_and_readd_applies_only_missing_items() {
    let path = std::env::temp_dir().join(format!("umbrella-{}.sqlite3", uuid::Uuid::new_v4()));
    let id = ProjectId::new("PVT_remove_test").unwrap();
    let project = Project {
        node_id: id.clone(),
        title: "Proyecto de prueba".into(),
        owner: "umbrella".into(),
        number: 1,
        visibility: ProjectVisibility::Publico,
        html_url: "https://github.com/users/umbrella/projects/1".into(),
        status: ProjectStatus::PendienteDeAgregar,
        availability: Availability::Disponible,
        added_at: None,
        description: String::new(),
        last_activity: OffsetDateTime::UNIX_EPOCH,
    };
    let make_repository = |calls: Arc<Mutex<GithubCalls>>| GithubProjectRepository {
        github: Box::new(TestGithub {
            project: project.clone(),
            calls,
        }),
        registry: Box::new(SqliteProjectsRegistryRepository::open(&path).unwrap()),
    };

    let first_calls = Arc::new(Mutex::new(GithubCalls::default()));
    let second_calls = Arc::new(Mutex::new(GithubCalls::default()));
    let first = make_repository(first_calls.clone());
    let second = make_repository(second_calls.clone());

    assert!(matches!(
        first.remove_project(&id).await,
        Err(ProjectFailureKind::NotFound)
    ));
    let added = first.add_project(&id).await.unwrap();
    assert_eq!(added.status, ProjectStatus::Agregado);
    let added_at = added.added_at.unwrap();

    let connection = rusqlite::Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER reject_removal
             BEFORE UPDATE ON umbrella_project_records
             WHEN NEW.last_operation = 'quitar'
             BEGIN
                SELECT RAISE(ABORT, 'test removal failure');
             END;",
        )
        .unwrap();

    assert!(matches!(
        first.remove_project(&id).await,
        Err(ProjectFailureKind::InvalidData)
    ));
    let failed = first.registry.find(&id).await.unwrap().unwrap();
    assert_eq!(failed.project.status, ProjectStatus::Agregado);
    assert_eq!(failed.project.added_at, Some(added_at));

    connection
        .execute_batch("DROP TRIGGER reject_removal;")
        .unwrap();

    let (removed, repeated) = tokio::join!(first.remove_project(&id), second.remove_project(&id));
    for result in [removed, repeated] {
        let removed = result.unwrap();
        assert_eq!(removed.status, ProjectStatus::PendienteDeAgregar);
        assert_eq!(removed.added_at, None);
        assert_eq!(removed.html_url, project.html_url);
    }
    let record = second.registry.find(&id).await.unwrap().unwrap().record;
    assert_eq!(record.added_at, added_at);
    first.remove_project(&id).await.unwrap();
    let repeated_record = second.registry.find(&id).await.unwrap().unwrap().record;
    assert_eq!(repeated_record.updated_at, record.updated_at);

    {
        let calls = first_calls.lock().unwrap();
        assert_eq!((calls.resolves, calls.reads, calls.applications.len()), (1, 1, 1));
        let calls = second_calls.lock().unwrap();
        assert_eq!((calls.resolves, calls.reads, calls.applications.len()), (0, 0, 0));
    }

    let pending = second
        .list_projects(ProjectStatus::PendienteDeAgregar, None, None)
        .await
        .unwrap();
    assert_eq!(pending.items.len(), 1);
    assert_eq!(pending.items[0].node_id, id);

    let preview = second.preview_add_project(&id).await.unwrap();
    assert_eq!(preview.project.status, ProjectStatus::PendienteDeAgregar);
    assert!(preview.config_items.iter().any(|item| item.present));
    let missing: Vec<_> = preview
        .config_items
        .into_iter()
        .filter(|item| !item.present)
        .collect();
    assert!(!missing.is_empty());

    let readded = second.add_project(&id).await.unwrap();
    assert_eq!(readded.status, ProjectStatus::Agregado);
    assert_eq!(second_calls.lock().unwrap().applications.as_slice(), &[missing]);

    drop(connection);
    drop(first);
    drop(second);
    std::fs::remove_file(path).unwrap();
}

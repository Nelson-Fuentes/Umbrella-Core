use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use time::OffsetDateTime;

use crate::shared_kernel::ProjectId;
use crate::workspace::{
    domain::{
        entities::{
            project::{Project, ProjectVisibility},
            umbrella_project_record::RegistryOperation,
        },
        enums::{availability::Availability, project_status::ProjectStatus},
        ports::github_projects_port::{GithubProject, GithubProjectsPort},
        repositories::project_repository::{ProjectFailureKind, ProjectPage, ProjectRepository},
    },
    infrastructure::repositories::{
        github_project_repository::GithubProjectRepository,
        sqlite_projects_registry_repository::SqliteProjectsRegistryRepository,
    },
};

#[derive(Default)]
struct GithubCalls {
    resolves: usize,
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
        Ok(self.project.clone())
    }
}

#[tokio::test]
async fn removal_is_local_atomic_and_repeatable_and_readd_restores_registration() {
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
        first.remove_project("", &id).await,
        Err(ProjectFailureKind::NotFound)
    ));
    let added = first.add_project("", &id).await.unwrap();
    assert_eq!(added.status, ProjectStatus::Agregado);
    let added_at = added.added_at.unwrap();
    first.set_active_board("", &id).await.unwrap();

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
        first.remove_project("", &id).await,
        Err(ProjectFailureKind::InvalidData)
    ));
    let failed = first.registry.find("", &id).await.unwrap().unwrap();
    assert_eq!(failed.project.status, ProjectStatus::Agregado);
    assert_eq!(failed.project.added_at, Some(added_at));
    assert_eq!(second.active_board("").await.unwrap(), Some(id.clone()));

    connection
        .execute_batch("DROP TRIGGER reject_removal;")
        .unwrap();

    let (removed, repeated) = tokio::join!(
        first.remove_project("", &id),
        second.remove_project("", &id)
    );
    for result in [removed, repeated] {
        let removed = result.unwrap();
        assert_eq!(removed.status, ProjectStatus::PendienteDeAgregar);
        assert_eq!(removed.added_at, None);
        assert_eq!(removed.html_url, project.html_url);
    }
    let record = second.registry.find("", &id).await.unwrap().unwrap().record;
    assert_eq!(record.umbrella_project_id, "");
    assert_eq!(record.added_at, added_at);
    first.remove_project("", &id).await.unwrap();
    let repeated_record = second.registry.find("", &id).await.unwrap().unwrap().record;
    assert_eq!(repeated_record.updated_at, record.updated_at);

    {
        let calls = first_calls.lock().unwrap();
        assert_eq!(calls.resolves, 1);
        let calls = second_calls.lock().unwrap();
        assert_eq!(calls.resolves, 0);
    }

    let pending = second
        .list_projects("", ProjectStatus::PendienteDeAgregar, None, None)
        .await
        .unwrap();
    assert_eq!(pending.items.len(), 1);
    assert_eq!(pending.items[0].node_id, id);

    let preview = second.preview_add_project("", &id).await.unwrap();
    assert_eq!(preview.status, ProjectStatus::PendienteDeAgregar);

    let readded = second.add_project("", &id).await.unwrap();
    assert_eq!(readded.status, ProjectStatus::Agregado);
    assert_eq!(second.active_board("").await.unwrap(), None);
    assert_eq!(second_calls.lock().unwrap().resolves, 2);

    second.set_active_board("", &id).await.unwrap();
    let replacement = ProjectId::new("PVT_replacement").unwrap();
    first
        .registry
        .apply(
            "",
            &replacement,
            RegistryOperation::Agregar,
            Some(Project {
                node_id: replacement.clone(),
                ..project.clone()
            }),
        )
        .await
        .unwrap();
    first.set_active_board("", &replacement).await.unwrap();
    first.remove_project("", &id).await.unwrap();

    drop(connection);
    drop(first);
    drop(second);
    let reopened = make_repository(Arc::default());
    assert_eq!(reopened.active_board("").await.unwrap(), Some(replacement));
    drop(reopened);
    std::fs::remove_file(path).unwrap();
}

#[tokio::test]
async fn only_a_saved_repository_association_moves_projects_out_of_pending() {
    use crate::project_config::{
        domain::{entities::known_umbrella_project::KnownUmbrellaProject, repositories::known_projects_repository::KnownProjectsRepository},
        infrastructure::repositories::sqlite_known_projects_repository::SqliteKnownProjectsRepository,
    };
    let path = std::env::temp_dir().join(format!("umbrella-{}.sqlite3", uuid::Uuid::new_v4()));
    let id = ProjectId::new("PVT_shared_board").unwrap();
    let project = Project {
        node_id: id.clone(),
        title: "Tablero compartido".into(),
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
    let repository = GithubProjectRepository {
        github: Box::new(TestGithub {
            project,
            calls: Arc::default(),
        }),
        registry: Box::new(
            SqliteProjectsRegistryRepository::open(&path).unwrap(),
        ),
    };

    let created = repository.create_project("", "Nuevo", "umbrella").await.unwrap();
    assert_eq!(created.status, ProjectStatus::PendienteDeAgregar);
    assert!(repository.registry.find("", &id).await.unwrap().is_none());
    repository.add_project("legacy", &id).await.unwrap();
    let user = crate::shared_kernel::UserId::new(uuid::Uuid::new_v4()).unwrap();
    let legacy = repository.list_groups("legacy", user).await.unwrap();
    assert!(legacy[0].projects.is_empty());
    assert_eq!(legacy[1].projects[0].node_id, id);

    let registry = SqliteKnownProjectsRepository::open(&path).unwrap();
    let known = |name: &str| KnownUmbrellaProject {
        id: name.into(),
        provider: "github".into(),
        owner: "umbrella".into(),
        name: name.into(),
        display_name: None,
        local_path: None,
        is_active: true,
        last_opened_at: OffsetDateTime::UNIX_EPOCH,
    };
    registry.register_with_github_project(known("specs"), Some(id.as_str())).unwrap();
    assert!(registry.register_with_github_project(known("other"), Some(id.as_str())).is_err());
    let registered = registry.list().unwrap();
    assert_eq!(registered.len(), 1);
    assert!(registered[0].is_active);
    assert_eq!(registered[0].id, "specs");
    let global = repository.list_groups("", user).await.unwrap();
    assert_eq!(global[0].projects[0].node_id, id);
    assert!(global[1].projects.is_empty());

    // The historical operation must not alter the association or hide the
    // board after the known project is removed.
    repository.remove_project("legacy", &id).await.unwrap();
    assert!(repository.list_groups("", user).await.unwrap()[1].projects.is_empty());
    registry.register_and_activate(known("other")).unwrap();
    registry.activate("specs", OffsetDateTime::UNIX_EPOCH).unwrap();
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection.execute_batch(
        "CREATE TRIGGER reject_known_removal BEFORE DELETE ON known_umbrella_projects
         BEGIN SELECT RAISE(ABORT, 'test removal failure'); END;",
    ).unwrap();
    assert!(registry.remove("specs").is_err());
    assert!(registry.list().unwrap()[0].is_active);
    assert!(repository.list_groups("", user).await.unwrap()[1].projects.is_empty());
    connection.execute_batch("DROP TRIGGER reject_known_removal;").unwrap();
    drop(connection);

    registry.remove("specs").unwrap();
    let known = registry.list().unwrap();
    assert_eq!(known.len(), 1);
    assert_eq!(known[0].id, "other");
    assert!(!known[0].is_active);
    assert!(registry.remove("specs").is_err());
    let global = repository.list_groups("", user).await.unwrap();
    assert!(global[0].projects.is_empty());
    assert_eq!(global[1].projects[0].node_id, id);
    drop(registry);
    drop(repository);
    std::fs::remove_file(path).unwrap();
}

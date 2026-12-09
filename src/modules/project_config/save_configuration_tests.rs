use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use time::OffsetDateTime;

use crate::{
    project_config::{
        CURRENT_CONFIG_SCHEMA_VERSION, ConfigurationDraft, CreateRepositoryInput,
        ProjectConfigError, ProjectConfigService, PublishLocalRepositoryInput, RepositoryOrigin,
        RepositoryRefInput, RepositoryRole, RepositoryVisibility, SchemaCompatibilityStatus,
        WorkflowStatusInput,
        domain::{
            entities::{
                known_umbrella_project::KnownUmbrellaProject,
                project_configuration::{ConfigurationSnapshot, ProjectConfiguration},
            },
            ports::{
                local_git_port::{LocalGitPort, LocalRepository},
                remote_repository_port::RemoteRepositoryPort,
            },
            value_objects::{
                repository_ref::RepositoryRef,
                workflow_config::{WorkflowConfig, WorkflowStatus},
            },
        },
        infrastructure::{
            adapters::local_git_adapter::LocalGitAdapter,
            datasources::git_cli_datasource::GitCliDatasource,
            parsers::gitmodules_parser::GitmodulesParser,
            repositories::sqlite_known_projects_repository::SqliteKnownProjectsRepository,
        },
    },
    shared_kernel::FixedClock,
};

fn repository(name: &str) -> RepositoryRef {
    RepositoryRef {
        provider: "github".into(),
        owner: "owner".into(),
        name: name.into(),
        visibility: RepositoryVisibility::Private,
        origin: RepositoryOrigin::ExistingRemote,
    }
}

struct Remote {
    original: ProjectConfiguration,
    writes: Arc<Mutex<Vec<ProjectConfiguration>>>,
}

#[async_trait]
impl RemoteRepositoryPort for Remote {
    async fn list_destination_owners(&self) -> Result<Vec<String>, ProjectConfigError> {
        unreachable!()
    }
    async fn list_admin(&self) -> Result<Vec<RepositoryRef>, ProjectConfigError> {
        unreachable!()
    }

    async fn repository(
        &self,
        owner: &str,
        name: &str,
    ) -> Result<RepositoryRef, ProjectConfigError> {
        assert_eq!((owner, name), ("owner", "vault"));
        Ok(repository(name))
    }

    async fn admin_repository(
        &self,
        owner: &str,
        name: &str,
    ) -> Result<RepositoryRef, ProjectConfigError> {
        assert_eq!(owner, "owner");
        Ok(repository(name))
    }

    async fn create(
        &self,
        _: &str,
        name: &str,
        visibility: RepositoryVisibility,
        _: bool,
    ) -> Result<RepositoryRef, ProjectConfigError> {
        Ok(RepositoryRef {
            origin: RepositoryOrigin::CreatedRemote,
            visibility,
            ..repository(name)
        })
    }

    async fn is_empty(&self, _: &RepositoryRef) -> Result<bool, ProjectConfigError> {
        unreachable!()
    }

    async fn read_configuration(
        &self,
        _: &str,
        name: &str,
    ) -> Result<ConfigurationSnapshot, ProjectConfigError> {
        match name {
            "missing-config" => return Ok(ConfigurationSnapshot::from_read(None, None)),
            "unavailable" => return Err(ProjectConfigError::RemoteUnavailable),
            _ => {}
        }
        let writes = self.writes.lock().unwrap();
        Ok(ConfigurationSnapshot::from_config(
            writes.last().unwrap_or(&self.original).clone(),
        ))
    }

    async fn write_configuration(
        &self,
        config: &ProjectConfiguration,
    ) -> Result<(), ProjectConfigError> {
        self.writes.lock().unwrap().push(config.clone());
        Ok(())
    }

    async fn read_gitmodules(
        &self,
        _: &RepositoryRef,
    ) -> Result<Option<String>, ProjectConfigError> {
        Ok(Some(
            "[submodule \"vault\"]\npath = vault\nurl = ../vault.git\n".into(),
        ))
    }
}

struct Local;

impl LocalGitPort for Local {
    fn inspect(&self, path: &str) -> Result<LocalRepository, ProjectConfigError> {
        let specs = path == "/local/specs";
        Ok(LocalRepository {
            is_git_repo: true,
            has_remote: specs,
            remote_owner: specs.then(|| "owner".into()),
            remote_name: specs.then(|| "specs".into()),
            suggested_name: "published".into(),
        })
    }

    fn ensure_commit_exists(&self, _: &str) -> Result<(), ProjectConfigError> {
        Ok(())
    }

    fn read_gitmodules(&self, _: &str) -> Result<Option<String>, ProjectConfigError> {
        Ok(None)
    }

    fn publish(&self, path: &str, target: &RepositoryRef) -> Result<(), ProjectConfigError> {
        assert_eq!(path, "/local/published");
        assert_eq!(target.name, "published");
        Ok(())
    }
}

fn workflow(name: &str) -> Vec<WorkflowStatusInput> {
    vec![WorkflowStatusInput {
        name: name.into(),
        color_hex: None,
    }]
}

fn service(version: u32) -> (ProjectConfigService, Arc<Mutex<Vec<ProjectConfiguration>>>) {
    service_with_vault(version, None)
}

fn service_with_vault(
    version: u32,
    vault: Option<super::VaultConfig>,
) -> (ProjectConfigService, Arc<Mutex<Vec<ProjectConfiguration>>>) {
    let writes = Arc::new(Mutex::new(Vec::new()));
    let service = ProjectConfigService {
        registry: Box::new(SqliteKnownProjectsRepository::open(Path::new(":memory:")).unwrap()),
        remote: Box::new(Remote {
            original: ProjectConfiguration {
                vault,
                schema_version: version,
                specs_repository: repository("specs"),
                vault_repository: None,
                submodules: vec![],
                workflow: WorkflowConfig::new(vec![WorkflowStatus {
                    name: "Original".into(),
                    order: 0,
                    color_hex: None,
                }])
                .unwrap(),
                updated_at: OffsetDateTime::UNIX_EPOCH,
            },
            writes: Arc::clone(&writes),
        }),
        local: Box::new(LocalGitAdapter(GitCliDatasource)),
        parser: Box::new(GitmodulesParser),
        clock: Arc::new(FixedClock::new(OffsetDateTime::UNIX_EPOCH)),
    };
    service
        .registry
        .register_and_activate(KnownUmbrellaProject {
            id: "test-project".into(),
            provider: "github".into(),
            owner: "owner".into(),
            name: "specs".into(),
            display_name: None,
            local_path: None,
            is_active: true,
            last_opened_at: OffsetDateTime::UNIX_EPOCH,
        })
        .unwrap();
    (service, writes)
}

#[tokio::test]
async fn saving_configuration_preserves_the_vault_block() {
    let vault = super::VaultConfig {
        managed_submodule: Some(false),
        mode: super::VaultMode::Submodule,
        origin: super::VaultOrigin::Existing,
        location: "vault/wiki".into(),
        rules_path: Some("REGLAS.md".into()),
        estructura_detectada: None,
    };
    let (service, writes) = service_with_vault(CURRENT_CONFIG_SCHEMA_VERSION, Some(vault.clone()));
    let saved = service.save_configuration("test-project", ConfigurationDraft {
        vault_repository: None,
        submodules: vec![],
        workflow: workflow("Edited"),
    }).await.unwrap().configuration.unwrap();
    let view = saved.vault.unwrap();
    assert!(view.submodule);
    assert_eq!(view.location, "vault/wiki");
    assert_eq!(writes.lock().unwrap()[0].vault.as_ref(), Some(&vault));
}

#[tokio::test]
async fn edits_only_write_when_the_combined_draft_is_saved() {
    let (service, writes) = service(CURRENT_CONFIG_SCHEMA_VERSION);
    let id = "test-project";
    let address = || RepositoryRefInput {
        owner: "owner".into(),
        name: "vault".into(),
    };

    service
        .link_repository(RepositoryRole::Vault, address())
        .await
        .unwrap();
    service
        .replace_linked_repository(RepositoryRole::Vault, None, true)
        .await
        .unwrap();
    let vault = service
        .link_submodule_as_vault(id, address())
        .await
        .unwrap()
        .configuration
        .unwrap()
        .vault_repository
        .unwrap();
    let modules = service.rescan_submodules(id).await.unwrap().submodules;
    service.save_workflow(id, workflow("Edited")).await.unwrap();
    assert!(writes.lock().unwrap().is_empty());

    let saved = service
        .save_configuration(
            id,
            ConfigurationDraft {
                vault_repository: Some(vault.clone()),
                submodules: modules.clone(),
                workflow: workflow("Edited"),
            },
        )
        .await
        .unwrap()
        .configuration
        .unwrap();
    assert_eq!(writes.lock().unwrap().len(), 1);
    assert_eq!(saved.vault_repository, Some(vault));
    assert_eq!(saved.submodules, modules);
    assert_eq!(saved.submodules[0].url.as_deref(), Some("../vault.git"));
    assert_eq!(saved.workflow.statuses[0].name, "Edited");

    assert_eq!(
        service.rescan_submodules(id).await.unwrap().submodules,
        saved.submodules
    );
    assert_eq!(writes.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn save_rejects_newer_schema_without_writing() {
    let (service, writes) = service(CURRENT_CONFIG_SCHEMA_VERSION + 1);
    let result = service
        .save_configuration(
            "test-project",
            ConfigurationDraft {
                vault_repository: None,
                submodules: vec![],
                workflow: workflow("Edited"),
            },
        )
        .await;
    assert_eq!(result.unwrap_err(), ProjectConfigError::ToolOutdated);
    assert!(writes.lock().unwrap().is_empty());
}

#[tokio::test]
async fn setup_preview_and_explicit_repository_actions_leave_configuration_and_registry_untouched()
{
    let (mut service, writes) = service(CURRENT_CONFIG_SCHEMA_VERSION);
    service.local = Box::new(Local);
    let draft = |name: &str| CreateRepositoryInput {
        role: RepositoryRole::Specs,
        owner: "owner".into(),
        name: name.into(),
        visibility: None,
    };
    let created = service
        .create_setup_repository(draft("created"))
        .await
        .unwrap();
    assert_eq!(created.origin, RepositoryOrigin::CreatedRemote);
    assert_eq!(created.visibility, RepositoryVisibility::Private);
    let published = service
        .publish_setup_repository(PublishLocalRepositoryInput {
            repository: draft("published"),
            local_path: "/local/published".into(),
        })
        .await
        .unwrap();
    assert_eq!(published.origin, RepositoryOrigin::PublishedFromLocal);
    let preview = service
        .preview_setup(RepositoryRefInput {
            owner: "owner".into(),
            name: "missing-config".into(),
        })
        .await
        .unwrap();
    assert!(!preview.workflow.statuses.is_empty());
    assert!(writes.lock().unwrap().is_empty());
    let known = service.list_known_projects().unwrap();
    assert_eq!(known.projects.len(), 1);
    assert_eq!(known.active_project_id.as_deref(), Some("test-project"));

    assert!(
        service
            .confirm_setup(preview.specs_repository.clone(), None, None, vec![])
            .await
            .is_err()
    );
    assert!(writes.lock().unwrap().is_empty());
    let saved = service
        .confirm_setup(
            preview.specs_repository,
            None,
            Some(repository("vault").into()),
            workflow("Confirmed"),
        )
        .await
        .unwrap();
    assert_eq!(writes.lock().unwrap().len(), 1);
    let configuration = saved.configuration.unwrap();
    assert_eq!(configuration.vault_repository.unwrap().name, "vault");
    assert_eq!(configuration.workflow.statuses[0].name, "Confirmed");
    let known = service.list_known_projects().unwrap();
    assert_eq!(known.projects.len(), 2);
    assert_eq!(
        known.active_project_id.as_deref(),
        Some(saved.project.id.as_str())
    );
}

#[tokio::test]
async fn setup_keeps_the_registration_when_local_configuration_cannot_be_synced() {
    let (mut service, writes) = service(CURRENT_CONFIG_SCHEMA_VERSION);
    service.local = Box::new(Local);
    let saved = service
        .confirm_setup(
            repository("specs").into(),
            Some("/local/specs".into()),
            None,
            workflow("Confirmed"),
        )
        .await
        .unwrap();

    assert_eq!(writes.lock().unwrap().len(), 1);
    assert!(saved.local_sync_warning.is_some());
    let known = service.list_known_projects().unwrap();
    assert_eq!(known.active_project_id.as_deref(), Some(saved.project.id.as_str()));
    assert!(known.projects.iter().any(|project| {
        project.id == saved.project.id && project.local_path.as_deref() == Some("/local/specs")
    }));
}

#[tokio::test]
async fn unconfigured_and_unavailable_known_projects_are_distinct() {
    let (service, _) = service(CURRENT_CONFIG_SCHEMA_VERSION);
    for name in ["missing-config", "unavailable"] {
        service
            .registry
            .register_and_activate(KnownUmbrellaProject {
                id: name.into(),
                provider: "github".into(),
                owner: "owner".into(),
                name: name.into(),
                display_name: None,
                local_path: None,
                is_active: true,
                last_opened_at: OffsetDateTime::UNIX_EPOCH,
            })
            .unwrap();
    }
    assert_eq!(service.list_known_projects().unwrap().projects.len(), 3);
    assert_eq!(
        service
            .load_project_configuration("missing-config")
            .await
            .unwrap()
            .compatibility,
        SchemaCompatibilityStatus::Unconfigured,
    );
    assert_eq!(
        service
            .load_project_configuration("unavailable")
            .await
            .unwrap_err(),
        ProjectConfigError::RemoteUnavailable
    );
}

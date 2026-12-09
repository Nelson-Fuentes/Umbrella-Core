use crate::project_config::domain::{
    entities::{
        known_umbrella_project::KnownUmbrellaProject, project_configuration::ProjectConfiguration,
    },
    enums::{RepositoryRole, RepositoryVisibility, SchemaCompatibilityStatus},
    ports::local_git_port::LocalRepository,
    value_objects::{
        recognized_submodule::RecognizedSubmodule,
        repository_ref::{RepositoryOrigin, RepositoryRef},
        workflow_config::WorkflowStatus,
    },
};

pub struct KnownProjectsView {
    pub projects: Vec<KnownProjectView>,
    pub active_project_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownProjectView {
    pub id: String,
    pub provider: String,
    pub owner: String,
    pub name: String,
    pub display_name: Option<String>,
    pub local_path: Option<String>,
    pub is_active: bool,
    pub last_opened_at: time::OffsetDateTime,
}

impl From<KnownUmbrellaProject> for KnownProjectView {
    fn from(project: KnownUmbrellaProject) -> Self {
        Self {
            id: project.id,
            provider: project.provider,
            owner: project.owner,
            name: project.name,
            display_name: project.display_name,
            local_path: project.local_path,
            is_active: project.is_active,
            last_opened_at: project.last_opened_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectConfigView {
    pub local_sync_warning: Option<String>,
    pub project: KnownProjectView,
    pub configuration: Option<ConfigurationView>,
    pub compatibility: SchemaCompatibilityStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigurationView {
    pub schema_version: u32,
    pub specs_repository: RepositoryRefView,
    pub vault_repository: Option<RepositoryRefView>,
    pub vault: Option<VaultView>,
    pub submodules: Vec<RecognizedSubmoduleView>,
    pub workflow: WorkflowView,
    pub updated_at: time::OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultView {
    pub location: String,
    pub submodule: bool,
    pub repository_url: Option<String>,
}

pub struct ConfigurationDraft {
    pub vault_repository: Option<RepositoryRefView>,
    pub submodules: Vec<RecognizedSubmoduleView>,
    pub workflow: Vec<WorkflowStatusInput>,
}

impl From<ProjectConfiguration> for ConfigurationView {
    fn from(config: ProjectConfiguration) -> Self {
        let vault = config.vault.map(|vault| VaultView {
            submodule: vault.mode == crate::project_config::VaultMode::Submodule,
            repository_url: config.submodules.iter()
                .find(|module| vault.location.starts_with(std::path::Path::new(&module.path)))
                .and_then(|module| module.url.clone()),
            location: vault.location.to_string_lossy().into_owned(),
        });
        Self {
            schema_version: config.schema_version,
            specs_repository: config.specs_repository.into(),
            vault_repository: config.vault_repository.map(Into::into),
            vault,
            submodules: config.submodules.into_iter().map(Into::into).collect(),
            workflow: WorkflowView {
                statuses: config
                    .workflow
                    .into_statuses()
                    .into_iter()
                    .map(Into::into)
                    .collect(),
            },
            updated_at: config.updated_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadProjectConfigurationView {
    pub config: Option<ProjectConfigView>,
    pub compatibility: SchemaCompatibilityStatus,
    pub current_schema_version: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryRefView {
    pub provider: String,
    pub owner: String,
    pub name: String,
    pub visibility: RepositoryVisibility,
    pub origin: RepositoryOrigin,
}

impl From<RepositoryRef> for RepositoryRefView {
    fn from(repository: RepositoryRef) -> Self {
        Self {
            provider: repository.provider,
            owner: repository.owner,
            name: repository.name,
            visibility: repository.visibility,
            origin: repository.origin,
        }
    }
}

pub struct RepositoryRefInput {
    pub owner: String,
    pub name: String,
}

impl From<RepositoryRefView> for RepositoryRef {
    fn from(repository: RepositoryRefView) -> Self {
        Self {
            provider: repository.provider,
            owner: repository.owner,
            name: repository.name,
            visibility: repository.visibility,
            origin: repository.origin,
        }
    }
}

pub struct CreateRepositoryInput {
    pub role: RepositoryRole,
    pub owner: String,
    pub name: String,
    pub visibility: Option<RepositoryVisibility>,
}

pub struct PublishLocalRepositoryInput {
    pub repository: CreateRepositoryInput,
    pub local_path: String,
}

pub struct AdminRepositoriesView {
    pub repositories: Vec<AdminRepoView>,
}

pub struct AdminRepoView {
    pub repository: RepositoryRefView,
    pub linked_as: Option<RepositoryRole>,
}

pub struct LocalRepositoryView {
    pub is_git_repo: bool,
    pub has_remote: bool,
    pub remote_owner: Option<String>,
    pub remote_name: Option<String>,
    pub suggested_name: String,
}

impl From<LocalRepository> for LocalRepositoryView {
    fn from(repo: LocalRepository) -> Self {
        Self {
            is_git_repo: repo.is_git_repo,
            has_remote: repo.has_remote,
            remote_owner: repo.remote_owner,
            remote_name: repo.remote_name,
            suggested_name: repo.suggested_name,
        }
    }
}

pub struct RescanSubmodulesView {
    pub submodules: Vec<RecognizedSubmoduleView>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecognizedSubmoduleView {
    pub name: String,
    pub path: String,
    pub url: Option<String>,
}

impl From<RecognizedSubmodule> for RecognizedSubmoduleView {
    fn from(module: RecognizedSubmodule) -> Self {
        Self {
            name: module.name,
            path: module.path,
            url: module.url,
        }
    }
}

impl From<RecognizedSubmoduleView> for RecognizedSubmodule {
    fn from(module: RecognizedSubmoduleView) -> Self {
        Self {
            name: module.name,
            path: module.path,
            url: module.url,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowView {
    pub statuses: Vec<WorkflowStatusView>,
}

pub struct WorkflowStatusInput {
    pub name: String,
    pub color_hex: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowStatusView {
    pub name: String,
    pub order: usize,
    pub color_hex: Option<String>,
}

impl From<WorkflowStatus> for WorkflowStatusView {
    fn from(status: WorkflowStatus) -> Self {
        Self {
            name: status.name,
            order: status.order,
            color_hex: status.color_hex,
        }
    }
}

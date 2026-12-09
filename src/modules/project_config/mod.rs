pub(crate) mod application;
pub(crate) mod domain;
pub(crate) mod infrastructure;
#[cfg(test)]
mod save_configuration_tests;
mod vault_configuration;

pub use application::{ProjectConfigService, dto::project_config_views::*};
pub use domain::value_objects::vault_configuration::*;
pub use vault_configuration::{clear_vault_configuration, read_vault_configuration, save_vault_configuration};
pub use domain::{
    ProjectConfigError,
    entities::project_configuration::CURRENT_CONFIG_SCHEMA_VERSION,
    enums::{RepositoryRole, RepositoryVisibility, SchemaCompatibilityStatus},
    ports::local_git_port::{CloneCancellation, CloneDestination},
    value_objects::repository_ref::RepositoryOrigin,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// Local project selected in Umbrella. Reading this view requires no remote access.
pub struct ActiveSpecsRepository {
    pub project_id: String,
    pub project_name: String,
    pub path: Option<PathBuf>,
}

use crate::{
    authentication::SessionQueryPort,
    shared_kernel::{Clock, SystemClock},
};

use infrastructure::{
    adapters::{
        github_remote_repository_adapter::GithubRemoteRepositoryAdapter,
        local_git_adapter::LocalGitAdapter,
    },
    datasources::{
        git_cli_datasource::GitCliDatasource, github_rest_datasource::GithubRestDatasource,
    },
    parsers::gitmodules_parser::GitmodulesParser,
    repositories::sqlite_known_projects_repository::SqliteKnownProjectsRepository,
};

impl ProjectConfigService {
    /// Token de la sesión para que Git lea repositorios privados de GitHub.
    pub async fn clone_token(&self) -> Result<String, ProjectConfigError> {
        self.remote.clone_token().await
    }

    pub async fn active_specs_branch(&self, project_id: &str) -> Option<String> {
        let project = self.active_specs_repository().ok()??;
        if project.project_id != project_id {
            return None;
        }
        self.local.current_branch(project.path.as_deref()?).await
    }

    pub fn active_specs_repository(
        &self,
    ) -> Result<Option<ActiveSpecsRepository>, ProjectConfigError> {
        Ok(self
            .registry
            .list()?
            .into_iter()
            .find(|project| project.is_active)
            .map(|project| ActiveSpecsRepository {
                project_id: project.id,
                project_name: project.name,
                path: project.local_path.map(PathBuf::from).filter(|path| {
                    path.is_absolute() && path.is_dir() && path.join(".git").exists()
                }),
            }))
    }

    /// Opens the local index and uses the supplied session for GitHub requests.
    /// OAuth sessions need repository scopes for creation and Contents writes.
    pub fn open(
        data_dir: &Path,
        session: Arc<dyn SessionQueryPort>,
    ) -> Result<Self, ProjectConfigError> {
        Self::with_clock(data_dir, session, Arc::new(SystemClock))
    }

    pub(crate) fn with_clock(
        data_dir: &Path,
        session: Arc<dyn SessionQueryPort>,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, ProjectConfigError> {
        std::fs::create_dir_all(data_dir).map_err(|_| ProjectConfigError::Registry)?;
        let registry =
            SqliteKnownProjectsRepository::open(&data_dir.join("projects_registry.sqlite3"))?;
        Ok(Self {
            registry: Box::new(registry),
            remote: Box::new(GithubRemoteRepositoryAdapter(GithubRestDatasource::new(
                "https://api.github.com"
                    .parse()
                    .expect("valid GitHub API URL"),
                session,
            ))),
            local: Box::new(LocalGitAdapter(GitCliDatasource)),
            parser: Box::new(GitmodulesParser),
            clock,
        })
    }
}

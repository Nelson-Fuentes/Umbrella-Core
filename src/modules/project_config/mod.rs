pub(crate) mod application;
pub(crate) mod domain;
pub(crate) mod infrastructure;
#[cfg(test)]
mod save_configuration_tests;

pub use application::{ProjectConfigService, dto::project_config_views::*};
pub use domain::{
    ProjectConfigError,
    entities::project_configuration::CURRENT_CONFIG_SCHEMA_VERSION,
    enums::{RepositoryRole, RepositoryVisibility, SchemaCompatibilityStatus},
    ports::local_git_port::{CloneCancellation, CloneDestination},
    value_objects::repository_ref::RepositoryOrigin,
};
use std::{path::Path, sync::Arc};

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

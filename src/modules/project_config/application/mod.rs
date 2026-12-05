pub mod dto;
mod usecases;

use crate::{
    project_config::domain::{
        ProjectConfigError,
        entities::known_umbrella_project::KnownUmbrellaProject,
        ports::{
            local_git_port::LocalGitPort, remote_repository_port::RemoteRepositoryPort,
            submodule_parser_port::SubmoduleParserPort,
        },
        repositories::known_projects_repository::KnownProjectsRepository,
    },
    shared_kernel::Clock,
};

pub struct ProjectConfigService {
    pub(crate) registry: Box<dyn KnownProjectsRepository>,
    pub(crate) remote: Box<dyn RemoteRepositoryPort>,
    pub(crate) local: Box<dyn LocalGitPort>,
    pub(crate) parser: Box<dyn SubmoduleParserPort>,
    pub(crate) clock: std::sync::Arc<dyn Clock>,
}

impl ProjectConfigService {
    fn known_project(&self, id: &str) -> Result<KnownUmbrellaProject, ProjectConfigError> {
        self.registry
            .list()?
            .into_iter()
            .find(|project| project.id == id)
            .ok_or(ProjectConfigError::ProjectNotFound)
    }
}

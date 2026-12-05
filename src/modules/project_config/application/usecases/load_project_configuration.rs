use super::super::{
    ProjectConfigService,
    dto::project_config_views::{LoadProjectConfigurationView, ProjectConfigView},
};
use crate::project_config::domain::{
    ProjectConfigError,
    entities::{
        known_umbrella_project::KnownUmbrellaProject,
        project_configuration::{
            CURRENT_CONFIG_SCHEMA_VERSION, ConfigurationSnapshot, ProjectConfiguration,
        },
    },
    value_objects::repository_ref::RepositoryRef,
};

pub(super) fn is_repository(repo: &RepositoryRef, owner: &str, name: &str) -> bool {
    repo.provider.eq_ignore_ascii_case("github")
        && repo.owner.eq_ignore_ascii_case(owner)
        && repo.name.eq_ignore_ascii_case(name)
}

pub(super) fn view(
    project: KnownUmbrellaProject,
    snapshot: ConfigurationSnapshot,
) -> ProjectConfigView {
    ProjectConfigView {
        local_sync_warning: None,
        project: project.into(),
        configuration: snapshot.config.map(Into::into),
        compatibility: snapshot.compatibility,
    }
}

impl ProjectConfigService {
    pub async fn load_project_configuration(
        &self,
        project_id: &str,
    ) -> Result<LoadProjectConfigurationView, ProjectConfigError> {
        let project = self.known_project(project_id)?;
        let snapshot = self.snapshot(&project).await?;
        Ok(LoadProjectConfigurationView {
            compatibility: snapshot.compatibility,
            current_schema_version: CURRENT_CONFIG_SCHEMA_VERSION,
            config: snapshot.config.is_some().then(|| view(project, snapshot)),
        })
    }

    pub(super) async fn snapshot(
        &self,
        project: &KnownUmbrellaProject,
    ) -> Result<ConfigurationSnapshot, ProjectConfigError> {
        self.remote
            .read_configuration(&project.owner, &project.name)
            .await
    }

    pub(super) async fn editable_configuration(
        &self,
        project: &KnownUmbrellaProject,
    ) -> Result<ProjectConfiguration, ProjectConfigError> {
        let snapshot = self.snapshot(project).await?;
        snapshot.ensure_writable()?;
        let config = snapshot.config.ok_or(ProjectConfigError::Unconfigured)?;
        if !is_repository(&config.specs_repository, &project.owner, &project.name) {
            return Err(ProjectConfigError::InvalidConfiguration);
        }
        Ok(config)
    }

    pub(super) async fn persist(
        &self,
        config: &mut ProjectConfiguration,
    ) -> Result<(), ProjectConfigError> {
        config.updated_at = self.clock.now();
        self.remote.write_configuration(config).await
    }
}

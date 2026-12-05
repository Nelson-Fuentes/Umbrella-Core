use super::{
    super::{
        ProjectConfigService,
        dto::project_config_views::{ConfigurationDraft, ProjectConfigView},
    },
    load_project_configuration::{is_repository, view},
    save_workflow::workflow_from_input,
};
use crate::project_config::{
    ProjectConfigError, domain::entities::project_configuration::ConfigurationSnapshot,
};

impl ProjectConfigService {
    /// Commits the edited fields together, using the registered project's repository.
    pub async fn save_configuration(
        &self,
        project_id: &str,
        draft: ConfigurationDraft,
    ) -> Result<ProjectConfigView, ProjectConfigError> {
        let project = self.known_project(project_id)?;
        let mut config = self.editable_configuration(&project).await?;
        config.vault_repository = draft.vault_repository.map(Into::into);
        if config.vault_repository.as_ref().is_some_and(|vault| {
            !vault.provider.eq_ignore_ascii_case("github")
                || is_repository(vault, &project.owner, &project.name)
        }) {
            return Err(ProjectConfigError::InvalidRepository);
        }
        config.submodules = draft.submodules.into_iter().map(Into::into).collect();
        config.workflow = workflow_from_input(draft.workflow)?;
        self.persist(&mut config).await?;
        Ok(view(project, ConfigurationSnapshot::from_config(config)))
    }
}


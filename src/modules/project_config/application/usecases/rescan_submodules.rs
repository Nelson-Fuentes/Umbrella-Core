use super::super::{ProjectConfigService, dto::project_config_views::RescanSubmodulesView};
use crate::project_config::domain::{
    ProjectConfigError, entities::project_configuration::ProjectConfiguration,
};

impl ProjectConfigService {
    pub async fn rescan_submodules(
        &self,
        project_id: &str,
    ) -> Result<RescanSubmodulesView, ProjectConfigError> {
        let project = self.known_project(project_id)?;
        let mut config = self.editable_configuration(&project).await?;
        self.scan(&mut config, None).await?;
        Ok(RescanSubmodulesView {
            submodules: config.submodules.into_iter().map(Into::into).collect(),
        })
    }

    pub(super) async fn scan(
        &self,
        config: &mut ProjectConfiguration,
        local_path: Option<&str>,
    ) -> Result<(), ProjectConfigError> {
        let contents = match local_path {
            Some(path) => self.local.read_gitmodules(path)?,
            None => {
                self.remote
                    .read_gitmodules(&config.specs_repository)
                    .await?
            }
        };
        config.submodules = self.parser.parse(contents.as_deref().unwrap_or_default())?;
        Ok(())
    }
}

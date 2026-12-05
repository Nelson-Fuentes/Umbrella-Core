use super::super::{
    ProjectConfigService,
    dto::project_config_views::{
        LocalRepositoryView, ProjectConfigView, PublishLocalRepositoryInput,
    },
};
use crate::project_config::{ProjectConfigError, RepositoryOrigin, RepositoryRole};

impl ProjectConfigService {
    pub fn inspect_local_repository(
        &self,
        local_path: &str,
    ) -> Result<LocalRepositoryView, ProjectConfigError> {
        self.local.inspect(local_path).map(Into::into)
    }

    pub async fn link_local_repository(
        &self,
        role: RepositoryRole,
        local_path: String,
    ) -> Result<ProjectConfigView, ProjectConfigError> {
        let target = self.vault_target(role).await?;
        let inspection = self.local.inspect(&local_path)?;
        let owner = inspection
            .remote_owner
            .ok_or(ProjectConfigError::InvalidRepository)?;
        let name = inspection
            .remote_name
            .ok_or(ProjectConfigError::InvalidRepository)?;
        let repo = self.remote.admin_repository(&owner, &name).await?;
        self.link(role, repo, Some(local_path), target).await
    }

    pub async fn publish_and_link_local_repository(
        &self,
        input: PublishLocalRepositoryInput,
    ) -> Result<ProjectConfigView, ProjectConfigError> {
        let request = input.repository;
        let target = self.vault_target(request.role).await?;
        let role = request.role;
        let repo = self
            .publish_setup_repository(PublishLocalRepositoryInput {
                repository: request,
                local_path: input.local_path.clone(),
            })
            .await?;
        self.link(role, repo.into(), Some(input.local_path), target)
            .await
    }

    pub async fn publish_setup_repository(
        &self,
        input: PublishLocalRepositoryInput,
    ) -> Result<super::super::dto::project_config_views::RepositoryRefView, ProjectConfigError>
    {
        let request = input.repository;
        let inspection = self.local.inspect(&input.local_path)?;
        if !inspection.is_git_repo {
            return Err(ProjectConfigError::InvalidRepository);
        }
        let mut repo = if inspection.has_remote {
            let owner = inspection
                .remote_owner
                .ok_or(ProjectConfigError::InvalidRepository)?;
            let name = inspection
                .remote_name
                .ok_or(ProjectConfigError::InvalidRepository)?;
            let same_destination = owner.eq_ignore_ascii_case(&request.owner)
                && name.eq_ignore_ascii_case(&request.name);
            if !same_destination {
                return Err(ProjectConfigError::ErrorPublicacion);
            }
            let mut repo = self.remote.admin_repository(&owner, &name).await?;
            if !self.remote.is_empty(&repo).await? {
                repo.origin = RepositoryOrigin::PublishedFromLocal;
                return Ok(repo.into());
            }
            // A failed push may have left an empty destination and a configured origin.
            self.local.ensure_commit_exists(&input.local_path)?;
            repo
        } else {
            self.local.ensure_commit_exists(&input.local_path)?;
            self.remote
                .create(
                    &request.owner,
                    &request.name,
                    request.visibility.unwrap_or_default(),
                    false,
                )
                .await?
        };
        self.local
            .publish(&input.local_path, &repo)
            .map_err(|_| ProjectConfigError::ErrorPublicacion)?;
        repo.origin = RepositoryOrigin::PublishedFromLocal;
        Ok(repo.into())
    }
}

use super::{
    super::{
        ProjectConfigService,
        dto::project_config_views::{
            AdminRepoView, AdminRepositoriesView, CreateRepositoryInput, ProjectConfigView,
            RepositoryRefInput,
        },
    },
    load_project_configuration::{is_repository, view},
    save_workflow::default_workflow,
};
use crate::project_config::domain::{
    ProjectConfigError,
    entities::{
        known_umbrella_project::KnownUmbrellaProject,
        project_configuration::{
            CURRENT_CONFIG_SCHEMA_VERSION, ConfigurationSnapshot, ProjectConfiguration,
        },
    },
    enums::{RepositoryRole, SchemaCompatibilityStatus},
    value_objects::repository_ref::RepositoryRef,
};

impl ProjectConfigService {
    pub async fn list_destination_owners(&self) -> Result<Vec<String>, ProjectConfigError> {
        self.remote.list_destination_owners().await
    }

    pub async fn list_admin_repositories(
        &self,
        search: Option<&str>,
    ) -> Result<AdminRepositoriesView, ProjectConfigError> {
        let repositories = self.remote.list_admin().await?;
        let active = self
            .registry
            .list()?
            .into_iter()
            .find(|project| project.is_active);
        let vault = match &active {
            Some(project) => self
                .snapshot(project)
                .await?
                .config
                .and_then(|config| config.vault_repository),
            None => None,
        };
        let search = search.unwrap_or_default().trim().to_lowercase();
        Ok(AdminRepositoriesView {
            repositories: repositories
                .into_iter()
                .filter(|repo| {
                    format!("{}/{}", repo.owner, repo.name)
                        .to_lowercase()
                        .contains(&search)
                })
                .map(|repo| {
                    let linked_as = if active
                        .as_ref()
                        .is_some_and(|p| is_repository(&repo, &p.owner, &p.name))
                    {
                        Some(RepositoryRole::Specs)
                    } else if vault
                        .as_ref()
                        .is_some_and(|v| is_repository(&repo, &v.owner, &v.name))
                    {
                        Some(RepositoryRole::Vault)
                    } else {
                        None
                    };
                    AdminRepoView {
                        repository: repo.into(),
                        linked_as,
                    }
                })
                .collect(),
        })
    }

    pub async fn link_repository(
        &self,
        role: RepositoryRole,
        repository: RepositoryRefInput,
    ) -> Result<ProjectConfigView, ProjectConfigError> {
        let vault_target = self.vault_target(role).await?;
        let repository = self
            .remote
            .admin_repository(&repository.owner, &repository.name)
            .await?;
        self.link(role, repository, None, vault_target).await
    }

    pub async fn create_and_link_repository(
        &self,
        input: CreateRepositoryInput,
    ) -> Result<ProjectConfigView, ProjectConfigError> {
        let vault_target = self.vault_target(input.role).await?;
        let role = input.role;
        let repository = self.create_setup_repository(input).await?.into();
        self.link(role, repository, None, vault_target).await
    }

    pub async fn create_setup_repository(
        &self,
        input: CreateRepositoryInput,
    ) -> Result<super::super::dto::project_config_views::RepositoryRefView, ProjectConfigError>
    {
        let repository = self
            .remote
            .create(
                &input.owner,
                &input.name,
                input.visibility.unwrap_or_default(),
                // Siempre con README inicial: un repositorio vacío no se puede
                // clonar ni agregar como submódulo sin problemas.
                true,
            )
            .await?;
        Ok(repository.into())
    }

    pub async fn replace_linked_repository(
        &self,
        role: RepositoryRole,
        new_repo: Option<RepositoryRefInput>,
        confirm: bool,
    ) -> Result<ProjectConfigView, ProjectConfigError> {
        if !confirm {
            return Err(ProjectConfigError::ConfirmationRequired);
        }
        match role {
            RepositoryRole::Specs => {
                let current = self.active_project()?;
                self.snapshot(&current).await?.ensure_writable()?;
                let repo = new_repo.ok_or(ProjectConfigError::InvalidRepository)?;
                self.link_repository(role, repo).await
            }
            RepositoryRole::Vault => {
                let (project, config) = self
                    .vault_target(role)
                    .await?
                    .ok_or(ProjectConfigError::Unconfigured)?;
                let repo = match new_repo {
                    Some(repo) => Some(
                        self.remote
                            .admin_repository(&repo.owner, &repo.name)
                            .await?,
                    ),
                    None => None,
                };
                Self::draft_vault(project, config, repo)
            }
        }
    }

    fn active_project(&self) -> Result<KnownUmbrellaProject, ProjectConfigError> {
        self.registry
            .list()?
            .into_iter()
            .find(|project| project.is_active)
            .ok_or(ProjectConfigError::Unconfigured)
    }

    pub(super) async fn vault_target(
        &self,
        role: RepositoryRole,
    ) -> Result<Option<(KnownUmbrellaProject, ProjectConfiguration)>, ProjectConfigError> {
        if role == RepositoryRole::Specs {
            return Ok(None);
        }
        let project = self.active_project()?;
        let config = self.editable_configuration(&project).await?;
        Ok(Some((project, config)))
    }

    pub async fn link_submodule_as_vault(
        &self,
        project_id: &str,
        repository: RepositoryRefInput,
    ) -> Result<ProjectConfigView, ProjectConfigError> {
        let project = self.known_project(project_id)?;
        let config = self.editable_configuration(&project).await?;
        let repository = self
            .remote
            .repository(&repository.owner, &repository.name)
            .await?;
        Self::draft_vault(project, config, Some(repository))
    }

    pub(super) async fn link(
        &self,
        role: RepositoryRole,
        repo: RepositoryRef,
        local_path: Option<String>,
        vault_target: Option<(KnownUmbrellaProject, ProjectConfiguration)>,
    ) -> Result<ProjectConfigView, ProjectConfigError> {
        match role {
            RepositoryRole::Specs => self.link_specs(repo, local_path).await,
            RepositoryRole::Vault => {
                let (project, config) = vault_target.ok_or(ProjectConfigError::Unconfigured)?;
                Self::draft_vault(project, config, Some(repo))
            }
        }
    }

    async fn link_specs(
        &self,
        repo: RepositoryRef,
        local_path: Option<String>,
    ) -> Result<ProjectConfigView, ProjectConfigError> {
        let mut snapshot = self
            .remote
            .read_configuration(&repo.owner, &repo.name)
            .await?;
        if snapshot.compatibility == SchemaCompatibilityStatus::Unconfigured {
            let mut config = ProjectConfiguration {
                schema_version: CURRENT_CONFIG_SCHEMA_VERSION,
                specs_repository: repo.clone(),
                vault_repository: None,
                vault: None,
                submodules: Vec::new(),
                workflow: default_workflow(),
                updated_at: self.clock.now(),
            };
            let just_published =
                repo.origin == crate::project_config::RepositoryOrigin::PublishedFromLocal;
            self.scan(
                &mut config,
                local_path.as_deref().filter(|_| just_published),
            )
            .await?;
            self.persist(&mut config).await?;
            snapshot = ConfigurationSnapshot {
                config: Some(config),
                compatibility: SchemaCompatibilityStatus::UpToDate,
            };
        }
        let project = self.registry.register_and_activate(KnownUmbrellaProject {
            id: uuid::Uuid::new_v4().to_string(),
            provider: repo.provider,
            owner: repo.owner,
            name: repo.name,
            display_name: None,
            local_path,
            is_active: true,
            last_opened_at: self.clock.now(),
        })?;
        Ok(view(project, snapshot))
    }

    fn draft_vault(
        project: KnownUmbrellaProject,
        mut config: ProjectConfiguration,
        vault: Option<RepositoryRef>,
    ) -> Result<ProjectConfigView, ProjectConfigError> {
        if vault
            .as_ref()
            .is_some_and(|repo| is_repository(repo, &project.owner, &project.name))
        {
            return Err(ProjectConfigError::InvalidRepository);
        }
        config.vault_repository = vault;
        Ok(view(project, ConfigurationSnapshot::from_config(config)))
    }
}

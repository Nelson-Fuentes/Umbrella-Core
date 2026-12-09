use super::{
    super::{
        ProjectConfigService,
        dto::project_config_views::{
            ConfigurationView, ProjectConfigView, RecognizedSubmoduleView, RepositoryRefInput, RepositoryRefView,
            WorkflowStatusInput,
        },
    },
    load_project_configuration::{is_repository, view},
    save_workflow::{default_workflow, workflow_from_input},
};
use crate::project_config::{
    ProjectConfigError, RepositoryOrigin,
    domain::{
        entities::{
            known_umbrella_project::KnownUmbrellaProject,
            project_configuration::{
                CURRENT_CONFIG_SCHEMA_VERSION, ConfigurationSnapshot, ProjectConfiguration,
            },
        },
        value_objects::repository_ref::RepositoryRef,
    },
};

impl ProjectConfigService {
    pub fn last_clone_parent(&self) -> Result<Option<String>, ProjectConfigError> {
        self.registry.clone_parent()
    }

    pub fn preview_local_submodules(&self, path: &str) -> Result<Vec<RecognizedSubmoduleView>, ProjectConfigError> {
        let contents = self.local.read_gitmodules(path)?;
        Ok(self.parser.parse(contents.as_deref().unwrap_or_default())?
            .into_iter().map(Into::into).collect())
    }

    pub async fn inspect_clone_destination(
        &self,
        parent: String,
        folder: String,
        specs: RepositoryRefInput,
    ) -> Result<crate::project_config::CloneDestination, ProjectConfigError> {
        let parent_to_remember = parent.clone();
        let destination = self.local.inspect_clone_destination(
            parent, folder, specs.owner, specs.name,
        ).await?;
        self.registry.remember_clone_parent(&parent_to_remember)?;
        Ok(destination)
    }

    pub async fn clone_specs_repository(
        &self,
        parent: String,
        folder: String,
        specs: RepositoryRefInput,
        submodules: bool,
        reuse_existing: bool,
        cancellation: crate::project_config::CloneCancellation,
    ) -> Result<String, ProjectConfigError> {
        let repository = self.remote.admin_repository(&specs.owner, &specs.name).await?;
        let token = self.remote.clone_token().await?;
        self.local.clone_repository(parent, folder, repository, token, submodules, reuse_existing, cancellation).await
    }

    pub async fn preview_setup(
        &self,
        specs: RepositoryRefInput,
    ) -> Result<ConfigurationView, ProjectConfigError> {
        let specs = self
            .remote
            .admin_repository(&specs.owner, &specs.name)
            .await?;
        self.setup_configuration(specs).await.map(Into::into)
    }

    pub async fn confirm_setup(
        &self,
        specs: RepositoryRefView,
        local_path: Option<String>,
        vault: Option<RepositoryRefView>,
        workflow: Vec<WorkflowStatusInput>,
    ) -> Result<ProjectConfigView, ProjectConfigError> {
        self.confirm_setup_with_github_project(specs, local_path, vault, workflow, None, None).await
    }

    pub async fn confirm_setup_with_github_project(
        &self,
        specs: RepositoryRefView,
        local_path: Option<String>,
        vault: Option<RepositoryRefView>,
        workflow: Vec<WorkflowStatusInput>,
        node_id: Option<String>,
        display_name: Option<String>,
    ) -> Result<ProjectConfigView, ProjectConfigError> {
        let workflow = workflow_from_input(workflow)?;
        let mut repository = self
            .remote
            .admin_repository(&specs.owner, &specs.name)
            .await?;
        repository.origin = specs.origin;
        if let Some(path) = &local_path {
            let local = self.local.inspect(path)?;
            if !local
                .remote_owner
                .as_deref()
                .is_some_and(|owner| owner.eq_ignore_ascii_case(&repository.owner))
                || !local
                    .remote_name
                    .as_deref()
                    .is_some_and(|name| name.eq_ignore_ascii_case(&repository.name))
            {
                return Err(ProjectConfigError::InvalidRepository);
            }
        }
        let mut configuration = self.setup_configuration(repository.clone()).await?;
        configuration.schema_version = CURRENT_CONFIG_SCHEMA_VERSION;
        configuration.workflow = workflow;
        configuration.vault_repository = match vault {
            Some(vault) => {
                if is_repository(&repository, &vault.owner, &vault.name) {
                    return Err(ProjectConfigError::InvalidRepository);
                }
                let mut remote = self
                    .remote
                    .admin_repository(&vault.owner, &vault.name)
                    .await?;
                remote.origin = vault.origin;
                Some(remote)
            }
            None => None,
        };
        self.scan(&mut configuration, local_path.as_deref()).await?;
        self.persist(&mut configuration).await?;
        let sync_repository = configuration.specs_repository.clone();
        let project = self
            .registry
            .register_with_github_project(KnownUmbrellaProject {
                id: uuid::Uuid::new_v4().to_string(),
                provider: repository.provider,
                owner: repository.owner,
                name: repository.name,
                display_name: display_name.filter(|name| !name.trim().is_empty()),
                local_path: local_path.clone(),
                is_active: true,
                last_opened_at: self.clock.now(),
            }, node_id.as_deref())
            .map_err(|_| ProjectConfigError::SetupRegistrationFailed)?;
        let mut result = view(
            project,
            ConfigurationSnapshot::from_config(configuration),
        );
        if let Some(path) = local_path
            && !self.local.has_local_configuration(&path)
        {
            let sync = match self.remote.clone_token().await {
                Ok(token) => self.local.sync_missing_configuration(
                    path, sync_repository, token,
                ).await,
                Err(error) => Err(error),
            };
            if sync.is_err() {
                result.local_sync_warning = Some(
                    "El proyecto se agregó. La copia local sigue sin .umbrella/config.json porque no se pudo actualizar mediante fast-forward de forma segura.".into(),
                );
            }
        }
        Ok(result)
    }

    async fn setup_configuration(
        &self,
        specs: RepositoryRef,
    ) -> Result<ProjectConfiguration, ProjectConfigError> {
        let snapshot = self
            .remote
            .read_configuration(&specs.owner, &specs.name)
            .await?;
        snapshot.ensure_writable()?;
        if let Some(mut configuration) = snapshot.config {
            if !is_repository(&configuration.specs_repository, &specs.owner, &specs.name) {
                return Err(ProjectConfigError::InvalidConfiguration);
            }
            configuration.specs_repository = RepositoryRef {
                origin: if specs.origin == RepositoryOrigin::ExistingRemote {
                    configuration.specs_repository.origin
                } else {
                    specs.origin
                },
                ..specs
            };
            return Ok(configuration);
        }
        Ok(ProjectConfiguration {
            schema_version: CURRENT_CONFIG_SCHEMA_VERSION,
            specs_repository: specs,
            vault_repository: None,
            vault: None,
            submodules: Vec::new(),
            workflow: default_workflow(),
            updated_at: self.clock.now(),
        })
    }
}

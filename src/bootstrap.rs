use std::path::PathBuf;
use std::sync::Arc;

#[cfg(any(test, debug_assertions))]
use crate::authentication::infrastructure::{
    adapters::github_identity_provider::github_descriptor,
    fakes::{
        fake_identity_provider::{FakeIdentityProvider, FakeScenario},
        memory_secret_store::MemorySecretStore,
    },
};
use crate::authentication::{
    CoreErrorView, LoginPort, SessionPort, SessionQueryPort,
    application::{service::AuthenticationService, services::provider_registry::ProviderRegistry},
    domain::{
        errors::AuthenticationError,
        ports::{identity_provider_port::IdentityProviderPort, secret_store_port::SecretStorePort},
    },
    infrastructure::{
        adapters::{
            broadcast_event_publisher::BroadcastEventPublisher,
            github_identity_provider::GithubIdentityProvider,
            keyring_secret_store::KeyringSecretStore,
        },
        config::github_config::GithubConfig,
        datasources::json_file_datasource::JsonFileDatasource,
        repositories::{
            json_session_repository::JsonSessionRepository,
            json_user_repository::JsonUserRepository,
        },
    },
};
use crate::project_config::ProjectConfigService;
use crate::shared_kernel::{Clock, SystemClock};
#[cfg(any(test, all(debug_assertions, feature = "test-support")))]
use crate::workspace::infrastructure::{
    datasources::mock_projects_datasource::MockProjectsDatasource,
    repositories::mock_project_repository::MockProjectRepository,
};
use crate::workspace::{
    ProjectQueryPort,
    application::usecases::ProjectQueries,
    domain::repositories::project_repository::ProjectRepository,
    infrastructure::{
        adapters::{
            authentication_current_user::AuthenticationCurrentUser,
            authentication_session_token::AuthenticationSessionToken,
            github_projects_adapter::GithubProjectsAdapter,
        },
        datasources::github_projects_graphql_datasource::GithubProjectsGraphqlDatasource,
        repositories::{
            github_project_repository::GithubProjectRepository,
            sqlite_projects_registry_repository::SqliteProjectsRegistryRepository,
        },
    },
};

#[derive(Debug)]
pub enum MockProjects {
    Default,
    Empty,
}

#[derive(Debug)]
pub enum ProviderMode {
    Real,
    #[cfg(any(test, debug_assertions))]
    Fake,
}

#[derive(Debug)]
pub struct CoreConfig {
    pub github_client_id: String,
    pub data_dir: Option<PathBuf>,
    pub mock_projects: MockProjects,
    pub provider_mode: ProviderMode,
    #[cfg(any(test, debug_assertions))]
    pub fake_scenario: FakeScenario,
}

pub struct UmbrellaCore {
    auth: Arc<AuthenticationService>,
    workspace: ProjectQueries,
    project_config: ProjectConfigService,
    agent_chat: Result<crate::agent_chat::ChatService, crate::agent_chat::ChatError>,
}

impl UmbrellaCore {
    pub fn bootstrap(config: CoreConfig) -> Result<Self, CoreErrorView> {
        Ok(Self::with_clock(config, Arc::new(SystemClock))?)
    }

    fn with_clock(config: CoreConfig, clock: Arc<dyn Clock>) -> Result<Self, AuthenticationError> {
        let (provider, secrets, fake): (
            Arc<dyn IdentityProviderPort>,
            Arc<dyn SecretStorePort>,
            bool,
        ) = match config.provider_mode {
            ProviderMode::Real => (
                Arc::new(GithubIdentityProvider::new(GithubConfig::new(
                    config.github_client_id,
                ))?),
                Arc::new(KeyringSecretStore),
                false,
            ),
            #[cfg(any(test, debug_assertions))]
            ProviderMode::Fake => (
                Arc::new(FakeIdentityProvider(
                    github_descriptor()?,
                    config.fake_scenario,
                )),
                Arc::new(MemorySecretStore::new(matches!(
                    config.fake_scenario,
                    FakeScenario::SecureStorageUnavailable
                ))),
                true,
            ),
        };
        let data_dir = config
            .data_dir
            .or_else(|| {
                directories::ProjectDirs::from("", "Umbrella", "Umbrella Projects").map(|dirs| {
                    if fake {
                        dirs.data_local_dir().join("fake")
                    } else {
                        dirs.data_local_dir().into()
                    }
                })
            })
            .ok_or(AuthenticationError::Initialization)?;
        JsonFileDatasource::clean_orphans(&data_dir)?;
        let auth = Arc::new(AuthenticationService {
            clock: clock.clone(),
            providers: ProviderRegistry::new(vec![provider]),
            attempts: Default::default(),
            users: Arc::new(JsonUserRepository(JsonFileDatasource(
                data_dir.join("users.json"),
            ))),
            sessions: Arc::new(JsonSessionRepository(JsonFileDatasource(
                data_dir.join("session.json"),
            ))),
            secrets,
            events: Arc::new(BroadcastEventPublisher::default()),
            session_operation: Default::default(),
        });
        let projects: Box<dyn ProjectRepository> = match config.provider_mode {
            ProviderMode::Real => {
                std::fs::create_dir_all(&data_dir)
                    .map_err(|_| AuthenticationError::Initialization)?;
                let tokens = Arc::new(AuthenticationSessionToken(auth.clone()));
                let github = GithubProjectsAdapter(GithubProjectsGraphqlDatasource::new(
                    reqwest::Client::new(),
                    tokens,
                ));
                let registry = SqliteProjectsRegistryRepository::open(
                    &data_dir.join("projects_registry.sqlite3"),
                )
                .map_err(|_| AuthenticationError::Initialization)?;
                Box::new(GithubProjectRepository {
                    github: Box::new(github),
                    registry: Box::new(registry),
                })
            }
            #[cfg(any(test, all(debug_assertions, feature = "test-support")))]
            ProviderMode::Fake => Box::new(MockProjectRepository(MockProjectsDatasource::new(
                matches!(config.mock_projects, MockProjects::Empty),
            ))),
            #[cfg(all(debug_assertions, not(test), not(feature = "test-support")))]
            ProviderMode::Fake => return Err(AuthenticationError::Initialization),
        };
        let workspace = ProjectQueries {
            users: Box::new(AuthenticationCurrentUser(auth.clone())),
            projects,
        };
        let project_config = ProjectConfigService::with_clock(&data_dir, auth.clone(), clock)
            .map_err(|_| AuthenticationError::Initialization)?;
        Ok(Self {
            auth,
            workspace,
            project_config,
            agent_chat: crate::agent_chat::ChatService::open(&data_dir),
        })
    }

    pub fn login(&self) -> &dyn LoginPort {
        self.auth.as_ref()
    }

    pub fn sessions(&self) -> &dyn SessionPort {
        self.auth.as_ref()
    }

    pub fn session_query(&self) -> &dyn SessionQueryPort {
        self.auth.as_ref()
    }

    pub fn project_query(&self) -> &dyn ProjectQueryPort {
        &self.workspace
    }

    pub fn project_config(&self) -> &ProjectConfigService {
        &self.project_config
    }

    pub fn agent_chat(&self) -> Result<&crate::agent_chat::ChatService, crate::agent_chat::ChatError> {
        self.agent_chat.as_ref().map_err(|error| *error)
    }
}

#[cfg(test)]
#[path = "../tests/workspace_projects/mod.rs"]
mod workspace_projects_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authentication::{PollOutcomeView, common::TestClock};

    #[test]
    fn bootstrap_reports_invalid_data_directory_as_internal() {
        let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::write(&path, []).unwrap();
        let result = UmbrellaCore::bootstrap(CoreConfig {
            github_client_id: String::new(),
            data_dir: Some(path.clone()),
            mock_projects: MockProjects::Default,
            provider_mode: ProviderMode::Real,
            fake_scenario: FakeScenario::default(),
        });
        std::fs::remove_file(path).unwrap();
        assert!(matches!(result, Err(error) if error.code == "internal"));
    }

    #[tokio::test]
    async fn logout_removes_corrupt_session_metadata() {
        let data_dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&data_dir).unwrap();
        let session_path = data_dir.join("session.json");
        std::fs::write(&session_path, "{").unwrap();
        let core = UmbrellaCore::bootstrap(CoreConfig {
            github_client_id: String::new(),
            data_dir: Some(data_dir.clone()),
            mock_projects: MockProjects::Default,
            provider_mode: ProviderMode::Fake,
            fake_scenario: FakeScenario::Success,
        })
        .unwrap();
        let mut events = core.sessions().subscribe_events();
        core.sessions().logout().await.unwrap();
        assert!(!session_path.exists());
        assert_eq!(
            events.recv().await.unwrap(),
            crate::authentication::SessionEventView::Closed
        );
        core.sessions().logout().await.unwrap();
        std::fs::remove_dir_all(data_dir).unwrap();
    }

    #[tokio::test]
    async fn login_persists_metadata_and_keeps_token_in_secret_store_only() {
        let clock = Arc::new(TestClock::default());
        let data_dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let core = UmbrellaCore::with_clock(
            CoreConfig {
                github_client_id: String::new(),
                data_dir: Some(data_dir.clone()),
                mock_projects: MockProjects::Default,
                provider_mode: ProviderMode::Fake,
                fake_scenario: FakeScenario::Success,
            },
            clock.clone(),
        )
        .unwrap();
        let mut events = core.sessions().subscribe_events();
        let mut last_session = None;
        for _ in 0..2 {
            let attempt = core.login().begin_login("github").await.unwrap();
            clock.advance(1);
            let PollOutcomeView::Authenticated { session } =
                core.login().poll_login(&attempt.attempt_id).await.unwrap()
            else {
                panic!("expected successful login");
            };
            if let Some(previous) = last_session.replace(session.session_id.clone()) {
                assert_eq!(
                    events.recv().await.unwrap(),
                    crate::authentication::SessionEventView::Closed
                );
                assert!(core.auth.secrets.get(&previous).await.unwrap().is_none());
            }
            assert_eq!(
                events.recv().await.unwrap(),
                crate::authentication::SessionEventView::Started {
                    session: session.clone()
                }
            );
            assert_eq!(
                core.auth
                    .secrets
                    .get(&session.session_id)
                    .await
                    .unwrap()
                    .as_deref(),
                Some("fake-token")
            );
            for file in ["session.json", "users.json"] {
                let contents = std::fs::read_to_string(data_dir.join(file)).unwrap();
                assert!(!contents.contains("fake-token"));
            }
        }
        std::fs::remove_dir_all(data_dir).unwrap();
    }

    #[tokio::test]
    async fn fake_failures_leave_no_session_or_session_event() {
        let clock = Arc::new(TestClock::default());
        for (fake_scenario, expected) in [
            (FakeScenario::Denied, "denied"),
            (FakeScenario::Expired, "expired"),
            (FakeScenario::ProviderUnavailable, "provider_unavailable"),
            (
                FakeScenario::SecureStorageUnavailable,
                "secure_storage_unavailable",
            ),
        ] {
            let data_dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
            let core = UmbrellaCore::with_clock(
                CoreConfig {
                    github_client_id: String::new(),
                    data_dir: Some(data_dir.clone()),
                    mock_projects: MockProjects::Default,
                    provider_mode: ProviderMode::Fake,
                    fake_scenario,
                },
                clock.clone(),
            )
            .unwrap();
            let providers = core.login().list_providers().await;
            assert_eq!(providers.len(), 1);
            assert_eq!(providers[0].id, "github");
            let challenge = core.login().begin_login("github").await.unwrap();
            assert_eq!(challenge.user_code.as_deref(), Some("TEST-CODE"));
            assert!(challenge.verification_uri.is_none());
            clock.advance(1);
            let mut events = core.sessions().subscribe_events();
            assert!(matches!(
                core.login().poll_login(&challenge.attempt_id).await.unwrap(),
                PollOutcomeView::Failed { reason, .. } if reason == expected
            ));
            assert!(core.session_query().current_session().await.is_none());
            assert!(core.sessions().restore_session().await.is_none());
            assert!(!data_dir.join("session.json").exists());
            assert!(matches!(
                events.0.try_recv(),
                Err(tokio::sync::broadcast::error::TryRecvError::Empty)
            ));
        }
    }
}

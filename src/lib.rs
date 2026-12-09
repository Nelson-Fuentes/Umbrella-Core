mod bootstrap;
mod modules;
#[cfg(target_os = "linux")]
mod linux_process;
pub mod shared_kernel;

pub use bootstrap::{CoreConfig, MockProjects, ProviderMode, UmbrellaCore};
#[cfg(any(test, debug_assertions))]
pub use modules::authentication::infrastructure::fakes::fake_identity_provider::FakeScenario;
pub use modules::{agent_chat, authentication, knowledge_vault, project_config, terminal, workspace};

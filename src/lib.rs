mod bootstrap;
mod modules;
pub mod shared_kernel;

pub use bootstrap::{CoreConfig, MockProjects, ProviderMode, UmbrellaCore};
#[cfg(any(test, debug_assertions))]
pub use modules::authentication::infrastructure::fakes::fake_identity_provider::FakeScenario;
pub use modules::{authentication, project_config, workspace};

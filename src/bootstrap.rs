use std::path::PathBuf;

#[derive(Debug)]
pub enum MockProjects {
    Default,
    Empty,
}

#[derive(Debug)]
pub enum ProviderMode {
    Real,
    Fake,
}

#[derive(Debug)]
pub struct CoreConfig {
    pub github_client_id: String,
    pub data_dir: Option<PathBuf>,
    pub mock_projects: MockProjects,
    pub provider_mode: ProviderMode,
}

pub struct UmbrellaCore;

impl UmbrellaCore {
    pub fn bootstrap(_config: CoreConfig) -> Self {
        Self
    }
}

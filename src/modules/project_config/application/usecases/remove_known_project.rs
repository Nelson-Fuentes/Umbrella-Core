use super::super::ProjectConfigService;
use crate::project_config::ProjectConfigError;

impl ProjectConfigService {
    pub fn remove_known_project(&self, id: &str) -> Result<(), ProjectConfigError> {
        self.registry.remove(id)
    }
}

use std::path::{Path, PathBuf};

use crate::project_config as pc;

use super::super::super::domain::{
    entities::{VaultConfig, VaultMode, VaultOrigin},
    ports::{VaultConfigRepository, VaultRemovalRepository},
};

pub(crate) struct ProjectVaultConfig<'a>(pub &'a pc::ProjectConfigService);

impl VaultRemovalRepository for ProjectVaultConfig<'_> {
    fn clear(&self, root: &Path) -> Result<(), String> {
        pc::clear_vault_configuration(root).map_err(|error| error.to_string())
    }
}

impl VaultConfigRepository for ProjectVaultConfig<'_> {
    fn project_root(&self, project_id: &str) -> Result<PathBuf, String> {
        self.0
            .active_specs_repository()
            .map_err(|error| error.to_string())?
            .filter(|project| project.project_id == project_id)
            .and_then(|project| project.path)
            .ok_or_else(|| {
                "El proyecto activo requiere una copia local del repositorio de especificaciones."
                    .into()
            })
    }

    fn read(&self, root: &Path) -> Result<Option<VaultConfig>, String> {
        let result = pc::read_vault_configuration(root).map_err(|error| error.to_string())?;
        result
            .map(|value| {
                Ok(VaultConfig {
                    managed_submodule: value.managed_submodule,
                    mode: match value.mode {
                        pc::VaultMode::Submodule => VaultMode::Submodule,
                        pc::VaultMode::SameRepo => VaultMode::SameRepo,
                    },
                    origin: match value.origin {
                        pc::VaultOrigin::Existing => VaultOrigin::Existing,
                        pc::VaultOrigin::NewEmpty => VaultOrigin::NewEmpty,
                        pc::VaultOrigin::NewTemplate => VaultOrigin::NewTemplate,
                    },
                    location: value.location,
                    rules_path: value.rules_path,
                    estructura_detectada: convert(value.estructura_detectada)?,
                })
            })
            .transpose()
    }

    fn save(&self, root: &Path, config: &VaultConfig) -> Result<(), String> {
        let value = pc::VaultConfig {
            managed_submodule: config.managed_submodule,
            mode: match config.mode {
                VaultMode::Submodule => pc::VaultMode::Submodule,
                VaultMode::SameRepo => pc::VaultMode::SameRepo,
            },
            origin: match config.origin {
                VaultOrigin::Existing => pc::VaultOrigin::Existing,
                VaultOrigin::NewEmpty => pc::VaultOrigin::NewEmpty,
                VaultOrigin::NewTemplate => pc::VaultOrigin::NewTemplate,
            },
            location: config.location.clone(),
            rules_path: config.rules_path.clone(),
            estructura_detectada: convert(config.estructura_detectada.as_ref())?,
        };
        pc::save_vault_configuration(root, &value).map_err(|error| error.to_string())
    }
}

fn convert<T: serde::Serialize, U: serde::de::DeserializeOwned>(value: T) -> Result<U, String> {
    serde_json::to_value(value)
        .and_then(serde_json::from_value)
        .map_err(|error| error.to_string())
}

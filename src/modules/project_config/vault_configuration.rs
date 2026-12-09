use std::{
    fs,
    path::{Path, PathBuf},
};

use serde_json::Value;

use super::{CURRENT_CONFIG_SCHEMA_VERSION, ProjectConfigError, VaultConfig};
use crate::shared_kernel::write_atomic;

fn read_local(root: &Path) -> Result<(PathBuf, Value), ProjectConfigError> {
    let parent = root.join(".umbrella");
    let path = parent.join("config.json");
    if !fs::symlink_metadata(parent).is_ok_and(|metadata| metadata.is_dir())
        || !fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_file())
    {
        return Err(ProjectConfigError::InvalidConfiguration);
    }
    let bytes = fs::read(&path).map_err(|_| ProjectConfigError::InvalidConfiguration)?;
    let config: Value =
        serde_json::from_slice(&bytes).map_err(|_| ProjectConfigError::InvalidConfiguration)?;
    let version = config["schema_version"]
        .as_u64()
        .ok_or(ProjectConfigError::InvalidConfiguration)?;
    if version > u64::from(CURRENT_CONFIG_SCHEMA_VERSION) {
        return Err(ProjectConfigError::ToolOutdated);
    }
    Ok((path, config))
}

pub fn read_vault_configuration(root: &Path) -> Result<Option<VaultConfig>, ProjectConfigError> {
    let (_, config) = read_local(root)?;
    serde_json::from_value(config["vault"].clone())
        .map_err(|_| ProjectConfigError::InvalidConfiguration)
}

pub fn save_vault_configuration(
    root: &Path,
    vault: &VaultConfig,
) -> Result<(), ProjectConfigError> {
    update_vault(root, serde_json::to_value(vault).map_err(|_| ProjectConfigError::InvalidConfiguration)?)
}

pub fn clear_vault_configuration(root: &Path) -> Result<(), ProjectConfigError> {
    update_vault(root, Value::Null)
}

fn update_vault(root: &Path, value: Value) -> Result<(), ProjectConfigError> {
    let (path, mut config) = read_local(root)?;
    config["vault"] = value;
    let mut bytes =
        serde_json::to_vec_pretty(&config).map_err(|_| ProjectConfigError::InvalidConfiguration)?;
    bytes.push(b'\n');
    write_atomic(&path, &bytes).map_err(|_| ProjectConfigError::InvalidConfiguration)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project_config::{VaultMode, VaultOrigin};

    #[test]
    fn reads_legacy_configuration_and_preserves_existing_fields() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir_all(dir.join(".umbrella")).unwrap();
        let path = dir.join(".umbrella/config.json");
        fs::write(
            &path,
            r#"{"schema_version":1,"vault_repository":null,"other":42}"#,
        )
        .unwrap();
        assert_eq!(read_vault_configuration(&dir).unwrap(), None);
        let config = VaultConfig {
            managed_submodule: None,
            mode: VaultMode::Submodule,
            origin: VaultOrigin::Existing,
            location: "Vault".into(),
            rules_path: None,
            estructura_detectada: None,
        };
        save_vault_configuration(&dir, &config).unwrap();
        assert_eq!(read_vault_configuration(&dir).unwrap(), Some(config));
        let value: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(value["other"], 42);
        assert!(value["vault_repository"].is_null());
        fs::remove_dir_all(dir).unwrap();
    }
}

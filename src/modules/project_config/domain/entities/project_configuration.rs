use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::super::{
    enums::SchemaCompatibilityStatus,
    value_objects::{
        recognized_submodule::RecognizedSubmodule, repository_ref::RepositoryRef,
        vault_configuration::VaultConfig,
        workflow_config::WorkflowConfig,
    },
};

pub const CURRENT_CONFIG_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectConfiguration {
    pub schema_version: u32,
    pub specs_repository: RepositoryRef,
    pub vault_repository: Option<RepositoryRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<VaultConfig>,
    pub submodules: Vec<RecognizedSubmodule>,
    pub workflow: WorkflowConfig,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

pub struct ConfigurationSnapshot {
    pub config: Option<ProjectConfiguration>,
    pub compatibility: SchemaCompatibilityStatus,
}

impl ConfigurationSnapshot {
    pub fn from_config(config: ProjectConfiguration) -> Self {
        let compatibility = Self::compatibility(u64::from(config.schema_version));
        Self {
            config: Some(config),
            compatibility,
        }
    }

    fn compatibility(version: u64) -> SchemaCompatibilityStatus {
        use std::cmp::Ordering;
        match version.cmp(&u64::from(CURRENT_CONFIG_SCHEMA_VERSION)) {
            Ordering::Less => SchemaCompatibilityStatus::NeedsUpgrade,
            Ordering::Equal => SchemaCompatibilityStatus::UpToDate,
            Ordering::Greater => SchemaCompatibilityStatus::ToolOutdated,
        }
    }

    pub fn from_read(version: Option<u64>, config: Option<ProjectConfiguration>) -> Self {
        let compatibility = match version {
            Some(version) if version > u64::from(CURRENT_CONFIG_SCHEMA_VERSION) => {
                SchemaCompatibilityStatus::ToolOutdated
            }
            _ if config.is_none() => SchemaCompatibilityStatus::Unconfigured,
            Some(version) => Self::compatibility(version),
            None => SchemaCompatibilityStatus::Unconfigured,
        };
        Self {
            config,
            compatibility,
        }
    }

    pub fn ensure_writable(&self) -> Result<(), super::super::ProjectConfigError> {
        if self.compatibility == SchemaCompatibilityStatus::ToolOutdated {
            return Err(super::super::ProjectConfigError::ToolOutdated);
        }
        Ok(())
    }
}

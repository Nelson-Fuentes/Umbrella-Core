use serde::{Deserialize, Serialize};

use super::super::enums::RepositoryVisibility;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepositoryOrigin {
    ExistingRemote,
    CreatedRemote,
    PublishedFromLocal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryRef {
    pub provider: String,
    pub owner: String,
    pub name: String,
    pub visibility: RepositoryVisibility,
    pub origin: RepositoryOrigin,
}

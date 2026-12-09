use std::path::PathBuf;

use crate::knowledge_vault::domain::{
    entities::VaultMode,
    ports::{GitPort, SubmoduleRemoval, VaultRemovalRepository},
};

#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VaultRemoval {
    pub location: PathBuf,
    /// Whether confirming also removes the submodule registration from Git.
    pub submodule: bool,
    #[serde(skip)]
    pub(crate) root: PathBuf,
}

pub(crate) fn preview(
    repository: &dyn VaultRemovalRepository,
    git: &dyn GitPort,
    project: &str,
) -> Result<Option<VaultRemoval>, String> {
    let root = repository.project_root(project)?;
    let Some(mut config) = repository.read(&root)? else {
        return Ok(None);
    };
    let stored_as_submodule = config.mode == VaultMode::Submodule;
    let module = super::link_vault::resolve_submodule(git, &root, &mut config)?;
    // Older Vaults created by Umbrella were given a unique submodule name.
    let detach = stored_as_submodule
        && module.is_some_and(|module| {
            module.path == config.location
                && config.managed_submodule.unwrap_or_else(|| {
                    module.name.strip_prefix("umbrella-vault-")
                        .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
                })
        });
    Ok(Some(VaultRemoval {
        location: config.location,
        submodule: detach,
        root,
    }))
}

pub(crate) fn execute(
    repository: &dyn VaultRemovalRepository,
    git: &(impl GitPort + SubmoduleRemoval),
    project: &str,
    confirmed: &VaultRemoval,
) -> Result<VaultRemoval, String> {
    let vault = preview(repository, git, project)?.ok_or("El proyecto no tiene un Vault vinculado.")?;
    if confirmed.location != vault.location || confirmed.submodule != vault.submodule {
        return Err("El Vault cambió. Revisa y confirma de nuevo.".into());
    }
    if vault.submodule {
        git.detach(&vault.root, &vault.location, &mut || repository.clear(&vault.root))?;
    } else {
        repository.clear(&vault.root)?;
    }
    Ok(vault)
}

#[cfg(test)]
#[path = "unlink_vault_tests.rs"]
mod tests;

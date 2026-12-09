use std::path::Path;

use crate::knowledge_vault::domain::{
    entities::VaultOrigin,
    ports::{FsPort, TemplatePort},
};

pub(super) fn execute(
    fs: &dyn FsPort,
    template: &dyn TemplatePort,
    destination: &Path,
    origin: VaultOrigin,
    new_repository: bool,
    persist: &mut dyn FnMut() -> Result<(), String>,
) -> Result<(), String> {
    fs.initialize_vault(
        destination,
        new_repository,
        &mut |staging| match origin {
            VaultOrigin::NewTemplate => template
                .copy_into(staging)
                .map_err(|error| format!("template_unavailable: {error}")),
            VaultOrigin::NewEmpty => fs
                .initialize_obsidian(staging)
                .map_err(|error| format!("No se pudo inicializar Obsidian. {error}")),
            VaultOrigin::Existing => Err("El Vault debe ser nuevo.".into()),
        },
        persist,
    )
}

#[cfg(test)]
#[path = "apply_template_tests.rs"]
mod tests;

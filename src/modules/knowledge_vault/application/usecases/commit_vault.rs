use std::path::Path;

use super::{link_vault::publishing_scope, start_feed::VaultScope};
use crate::knowledge_vault::domain::{
    entities::VaultConfig,
    ports::{FeedRepository, GitPort},
};

pub(crate) fn execute(
    git: &(impl FeedRepository + GitPort),
    root: &Path,
    config: &VaultConfig,
    message: &str,
    approved: bool,
    confirm_pointer: bool,
) -> Result<(), String> {
    if !approved || message.trim().is_empty() {
        return Err("Confirma el guardado e indica el mensaje del commit.".into());
    }
    if let Some((module, scope)) = publishing_scope(git, root, config)? {
        if confirm_pointer {
            git.check_publish_branch(root)?;
        }
        git.publish(&root.join(&module), &[scope], message)?;
        if confirm_pointer {
            git.publish(root, &[module], "Actualizar el puntero del Vault")?;
        }
    } else {
        git.publish(root, &VaultScope::new(config).git_paths(), message)?;
    }
    Ok(())
}

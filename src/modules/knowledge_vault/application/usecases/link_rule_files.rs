use std::{io, path::Path};

use serde::Serialize;

use super::propose_rules_merge::{APPROVED_MARKER, CLAUDE, message, points_to, propose};
use crate::knowledge_vault::domain::ports::{RuleFile, SymlinkPort};

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkOutcome {
    Linked,
    SymlinkUnsupported,
    Synchronized,
}

pub(crate) fn link(
    port: &impl SymlinkPort,
    root: &Path,
    expected: &[RuleFile; 2],
    content: &str,
    approved: bool,
    synchronized: bool,
) -> Result<LinkOutcome, String> {
    if !approved {
        return Err("Aprueba la mezcla antes de guardarla.".into());
    }
    let current = propose(port, root)?;
    if &current.files != expected {
        return Err("Los archivos cambiaron. Vuelve a abrir la mezcla para revisarlos.".into());
    }
    if content
        .strip_prefix(APPROVED_MARKER)
        .unwrap_or(content)
        .trim()
        .is_empty()
        || (!current.previously_approved
            && current
                .existing
                .iter()
                .flatten()
                .any(|text| !content.contains(text)))
    {
        return Err(
            "La mezcla debe conservar el contenido completo de los archivos existentes.".into(),
        );
    }
    let marked;
    let content = if content.starts_with(APPROVED_MARKER) {
        content
    } else {
        marked = format!("{APPROVED_MARKER}{content}");
        &marked
    };
    let primary = root.join(current.primary);
    let secondary = root.join(current.secondary);
    let previous = &current.files[usize::from(current.primary == CLAUDE)];
    if points_to(
        &current.files[usize::from(current.secondary == CLAUDE)],
        root,
        current.primary,
    ) {
        port.write(&primary, content).map_err(message)?;
        return Ok(LinkOutcome::Linked);
    }
    let temporary = root.join(format!(".rules-{}.tmp", uuid::Uuid::new_v4()));
    let outcome = match port.link_file(Path::new(current.primary), &temporary) {
        Ok(()) => LinkOutcome::Linked,
        Err(error) if unsupported(&error) && !synchronized => {
            return Ok(LinkOutcome::SymlinkUnsupported);
        }
        Err(error) if unsupported(&error) => {
            port.write(&temporary, content).map_err(message)?;
            LinkOutcome::Synchronized
        }
        Err(error) => return Err(message(error)),
    };
    let result = port
        .write(&primary, content)
        .map_err(message)
        .and_then(|()| {
            port.replace(&secondary, &temporary).map_err(|error| {
                let restored = match previous {
                    RuleFile::Text(text) => port.write(&primary, text),
                    RuleFile::Missing => port.remove(&primary),
                    RuleFile::Link(_) => unreachable!("El archivo principal nunca es un enlace"),
                };
                match restored {
                    Ok(()) => message(error),
                    Err(rollback) => format!(
                        "{} Tampoco se pudo restaurar {}: {rollback}",
                        message(error),
                        current.primary
                    ),
                }
            })
        });
    if result.is_err() {
        let _ = port.remove(&temporary);
    }
    result.map(|()| outcome)
}

fn unsupported(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied
    )
}

#[cfg(test)]
#[path = "link_rule_files_tests.rs"]
mod tests;

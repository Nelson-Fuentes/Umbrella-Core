use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::link_vault::same_repo_location;
use crate::knowledge_vault::domain::ports::{RulesFiles, VaultConfigRepository};

const DEFAULT_PATH: &str = "REGLAS.md";
pub(super) const DEFAULT_RULES: &str = "# Reglas del Vault · SDD Umbrella\n\n\
- Consulta primero el índice del Vault y sigue sus enlaces hasta el módulo pertinente.\n\
- Documenta una idea por nota, en la carpeta y con la plantilla que correspondan.\n\
- Usa nombres estables y wikilinks entre notas. Enlaza las especificaciones sin duplicarlas.\n\
- Actualiza las notas existentes con las herramientas de edición y registra el Ingest en el log.\n\
- Usa el estado pendiente establecido para las notas nuevas. Para una nota revisada, presenta una propuesta pendiente.\n";

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RulesView {
    pub content: String,
    pub path: String,
    pub is_default: bool,
    pub reviewed: bool,
    pub draft: bool,
}

pub(crate) fn read(
    repository: &dyn VaultConfigRepository,
    fs: &impl RulesFiles,
    project: &str,
) -> Result<Option<RulesView>, String> {
    let Some((root, paths)) = location(repository, fs, project)? else {
        return Ok(None);
    };
    current(fs, &root, paths).map(Some)
}

pub(crate) fn save(
    repository: &dyn VaultConfigRepository,
    fs: &impl RulesFiles,
    project: &str,
    expected: &RulesView,
    content: &str,
    approved: bool,
    confirm_reviewed: bool,
) -> Result<RulesView, String> {
    let (root, paths) = location(repository, fs, project)?
        .ok_or("Vincula el Vault antes de guardar sus reglas.")?;
    let current = current(fs, &root, paths)?;
    if !approved {
        return Err("Aprueba la propuesta antes de guardar las reglas.".into());
    }
    if &current != expected {
        return Err("Las reglas cambiaron. Vuelve a abrir el editor antes de guardarlas.".into());
    }
    if current.reviewed && !confirm_reviewed {
        return Err("Confirma el cambio de las reglas revisadas.".into());
    }
    if content.trim().is_empty() {
        return Err("Escribe las reglas antes de guardarlas.".into());
    }
    let path = Path::new(&current.path);
    fs.save_rules(&root, path, content)?;
    current_at(fs, &root, path)?.ok_or_else(|| "No se encontraron las reglas guardadas.".into())
}

fn location(
    repository: &dyn VaultConfigRepository,
    fs: &impl RulesFiles,
    project: &str,
) -> Result<Option<(PathBuf, Vec<PathBuf>)>, String> {
    let project_root = repository.project_root(project)?;
    let Some(config) = repository.read(&project_root)? else {
        return Ok(None);
    };
    let location = same_repo_location(&config.location)?;
    fs.validate_vault_directory(&project_root, &location)?;
    let paths = candidates(config.rules_path, location != Path::new("."));
    Ok(Some((project_root.join(location), paths)))
}

pub(crate) fn candidates(configured: Option<PathBuf>, include_agent_rules: bool) -> Vec<PathBuf> {
    let mut paths = Vec::from_iter(configured);
    paths.push(DEFAULT_PATH.into());
    paths.extend(
        [
            "RULES.md",
            "LLM_WIKI_SCHEMA.md",
            "00_Schema/LLM_WIKI_SCHEMA.md",
        ]
        .map(PathBuf::from),
    );
    if include_agent_rules {
        paths.extend(["AGENTS.md", "CLAUDE.md"].map(PathBuf::from));
    }
    paths
}

pub(crate) fn current(fs: &impl RulesFiles, root: &Path, paths: Vec<PathBuf>) -> Result<RulesView, String> {
    for path in paths {
        if let Some(rules) = current_at(fs, root, &path)? {
            return Ok(rules);
        }
    }
    Ok(RulesView {
        content: DEFAULT_RULES.into(),
        path: DEFAULT_PATH.into(),
        is_default: true,
        reviewed: false,
        draft: false,
    })
}

fn current_at(fs: &impl RulesFiles, root: &Path, path: &Path) -> Result<Option<RulesView>, String> {
    Ok(fs.read_rules(root, path)?.map(|(rules, draft)| RulesView {
        content: rules.contenido,
        path: path.to_string_lossy().into_owned(),
        is_default: false,
        reviewed: rules.revisado,
        draft,
    }))
}

#[cfg(test)]
#[path = "save_rules_tests.rs"]
mod tests;

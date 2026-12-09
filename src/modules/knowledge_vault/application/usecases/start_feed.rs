use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use crate::agent_chat::{ChatService, parse_agent_id};
use crate::knowledge_vault::domain::{
    entities::VaultConfig,
    ports::{FeedRepository, GitPort},
};

use super::{
    note_workflow,
    save_rules::{DEFAULT_RULES, RulesView},
    start_rules_chat::RulesChat,
};

pub(crate) struct VaultScope {
    pub location: PathBuf,
    pub owned: BTreeSet<PathBuf>,
}

impl VaultScope {
    pub fn new(config: &VaultConfig) -> Self {
        let mut owned: BTreeSet<_> = [
            "00_Schema",
            "01_Index",
            "02_Architecture",
            "03_Modules",
            "04_Business_Rules",
            "05_Queries_and_Syntheses",
            "06_Logs",
            "Bienvenido.md",
            "REGLAS.md",
            "RULES.md",
            "LLM_WIKI_SCHEMA.md",
            ".obsidian",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();
        if let Some(path) = &config.rules_path
            && path
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)))
        {
            owned.insert(path.clone());
        }
        Self {
            location: config.location.clone(),
            owned,
        }
    }

    pub fn owns(&self, path: &Path) -> bool {
        self.location != Path::new(".") || self.owned.iter().any(|owned| path.starts_with(owned))
    }

    pub fn git_paths(&self) -> Vec<PathBuf> {
        if self.location == Path::new(".") {
            return self.owned.iter().cloned().collect();
        }
        vec![self.location.clone()]
    }
}

#[derive(serde::Serialize)]
pub struct FeedPreview {
    pub warnings: Vec<String>,
    pub areas: Vec<(PathBuf, usize)>,
    pub default_rules: bool,
    pub revision: String,
}

pub(crate) fn prepare(
    git: &(impl FeedRepository + GitPort),
    root: &Path,
    config: &VaultConfig,
    rules: &RulesView,
) -> Result<FeedPreview, String> {
    let scope = VaultScope::new(config);
    let vault = root.join(&config.location);
    let (repository, paths) = match super::link_vault::publishing_scope(git, root, config)? {
        Some((module, scope)) => (root.join(module), vec![scope]),
        None => (root.to_path_buf(), scope.git_paths()),
    };
    git.check_write(&vault)?;
    let mut warnings = Vec::new();
    let mut dirty = false;
    for path in paths {
        dirty |= git.pending(&repository, &path)?;
    }
    if dirty {
        warnings.push("El Vault tiene cambios locales. Revísalos antes de continuar.".into());
    }
    let known_remote_changes = git.diverged(&repository)?;
    match git.remote_advanced(&repository) {
        Ok(true) => warnings.push("La rama remota contiene cambios. Otro equipo pudo haber alimentado el Vault.".into()),
        _ if known_remote_changes => warnings.push("La referencia remota conocida tiene cambios. Otro equipo pudo haber alimentado el Vault.".into()),
        Err(error) => warnings.push(error),
        _ => {}
    }
    if rules.draft {
        warnings.push(
            "Las reglas propias están en borrador. Se aplicarán las reglas de SDD Umbrella y se conservará la configuración de estado del Vault.".into(),
        );
    }
    let sources = git.sources(root)?.into_iter().filter(|path| {
        !config.excludes_feed_source(path, &scope.git_paths())
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
    });
    let mut areas = std::collections::BTreeMap::new();
    for path in sources {
        let parts: Vec<_> = path.iter().collect();
        let depth = if parts.first().is_some_and(|part| *part == "specs") {
            2
        } else {
            1
        };
        let area: PathBuf = parts.into_iter().take(depth).collect();
        *areas.entry(area).or_insert(0) += 1;
    }
    let revision = super::list_notes::hash(&format!(
        "{root:?} {repository:?} {config:?} {rules:?} {warnings:?} {areas:?}"
    ));
    Ok(FeedPreview {
        warnings,
        areas: areas.into_iter().collect(),
        default_rules: rules.is_default || rules.draft,
        revision: format!("{revision:016x}"),
    })
}

pub(crate) fn confirm(
    preview: &FeedPreview,
    expected: &str,
    confirmed: bool,
) -> Result<(), String> {
    if preview.revision != expected {
        return Err("Cambió la configuración, el alcance o el estado del Vault. Revisa la alimentación antes de continuar.".into());
    }
    if !preview.warnings.is_empty() && !confirmed {
        return Err(preview.warnings.join("\n"));
    }
    if preview.areas.is_empty() {
        return Err(
            "El repositorio de especificaciones no contiene fuentes Markdown versionadas.".into(),
        );
    }
    Ok(())
}

pub(crate) fn prompt(
    vault: &Path,
    scope: &VaultScope,
    config: &VaultConfig,
    rules: &RulesView,
    preview: &FeedPreview,
) -> Result<String, String> {
    let areas = serde_json::to_string(&preview.areas).map_err(|error| error.to_string())?;
    let structure =
        serde_json::to_string(&config.estructura_detectada).map_err(|error| error.to_string())?;
    let owned = serde_json::to_string(&scope.git_paths()).map_err(|error| error.to_string())?;
    let custom = if preview.default_rules {
        ""
    } else {
        &rules.content
    };
    let workflow = note_workflow::resolve(rules);
    let field = &workflow.field;
    let pending = &workflow.pending;
    let approved = &workflow.approved;
    let legacy = if workflow.source.is_none() {
        " En una nota existente que solo tenga `estado`, conserva esa clave."
    } else {
        ""
    };
    Ok(format!(
        "Alimentación del Vault\n\nAlimenta el Vault en {vault:?}. El directorio de trabajo es el repositorio de especificaciones. \
         Lee solo los Markdown versionados del repositorio de especificaciones en las áreas indicadas. \
         No leas repositorios anidados, enlaces simbólicos ni rutas propias del Vault como fuentes: {owned}. \
         Edita únicamente notas dentro del Vault y nunca ejecutes commit, push ni cambies de rama o configuración. \
         Graphify y los grafos de código están fuera de alcance: no los menciones en las notas.\n\n\
         Consulta primero su índice, sus reglas y sus notas existentes. Antes de crear una nota busca su ID, tema y enlaces. \
         Reutiliza la ruta existente y omite las notas cuyo contenido no cambia. La segunda pasada no debe duplicar notas. \
         En el frontmatter de toda nota creada o modificada, usa el campo `{field}` \
         con el valor pendiente `{pending}`. El valor aprobado es `{approved}`.{legacy} \
         Para notas o reglas con revisado: true conserva íntegro el archivo y presenta la propuesta pendiente por separado. \
         Conserva los cambios ajenos y escribe cada nota completa mediante reemplazo atómico.\n\n\
         Áreas y cantidad de archivos: {areas}. Trabaja en un área por turno, en tandas de hasta diez archivos, \
         y lee cada archivo grande en rangos. Detente al terminar la tanda y enumera las notas creadas o modificadas, \
         las áreas y archivos cubiertos y lo que falta. Espera confirmación antes de la tanda siguiente. \
         Si se interrumpe el trabajo, contrasta el último informe con las notas en disco antes de retomar el primer archivo pendiente.\n\n\
         Estructura confirmada: {structure}\n\n{DEFAULT_RULES}\n\n\
         Reglas particulares del Vault (prevalecen sobre la metodología):\n{custom}"
    ))
}

pub(crate) async fn open(
    chat: &ChatService,
    project: &str,
    root: &Path,
    agent: &str,
    model: Option<&str>,
    effort: Option<&str>,
    prompt: String,
) -> Result<RulesChat, String> {
    let agent = parse_agent_id(agent).map_err(|e| format!("agent_unavailable: {e}"))?;
    let available = chat
        .list_agents(Some(root))
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|entry| entry.agent == agent && entry.status == "available")
        .ok_or("agent_unavailable: Elige otro agente.")?;
    if model.is_some_and(|model| {
        !available.free_model_entry && !available.models.iter().any(|value| value == model)
    }) {
        return Err("agent_unavailable: Elige otro modelo.".into());
    }
    if let Some(effort) = effort
        && !available
            .efforts
            .get(model.unwrap_or_default())
            .is_some_and(|levels| levels.iter().any(|level| level == effort))
    {
        return Err("agent_unavailable: Elige otro nivel de esfuerzo.".into());
    }
    let session = chat
        .create_session_with_effort(project, agent, model, effort)
        .map_err(|e| e.to_string())?;    Ok(RulesChat {
        session_id: session.id,
        prompt,
    })
}

#[cfg(test)]
#[path = "start_feed_tests.rs"]
mod tests;

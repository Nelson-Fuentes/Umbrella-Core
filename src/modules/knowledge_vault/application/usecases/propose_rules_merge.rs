use std::{io, path::Path};

use serde::{Deserialize, Serialize};

use crate::knowledge_vault::domain::ports::{RuleFile, SymlinkPort};

pub(super) const AGENTS: &str = "AGENTS.md";
pub(super) const CLAUDE: &str = "CLAUDE.md";
pub(super) const APPROVED_MARKER: &str = "<!-- umbrella:approved-agent-rules -->\n";
pub(super) const DEFAULT: &str = "## Base de conocimiento · SDD Umbrella\n\n\
- Empieza por el índice del Vault y sigue sus enlaces hasta la nota necesaria.\n\
- Lee solo las notas del módulo en el que trabajas. Consulta otras notas únicamente si están enlazadas.\n\
- Escribe con las herramientas de edición del agente.\n\
- Mantén las propuestas en `draft` hasta su aprobación. Respeta las notas `approved` y propone los cambios a las notas revisadas.\n";

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct RulesMerge {
    pub(super) files: [RuleFile; 2],
    #[serde(skip)]
    pub(super) previously_approved: bool,
    pub existing: [Option<String>; 2],
    pub defaults: &'static str,
    pub proposed: String,
    pub primary: &'static str,
    pub secondary: &'static str,
    pub diverged: bool,
}

pub(super) fn points_to(file: &RuleFile, root: &Path, name: &str) -> bool {
    matches!(file, RuleFile::Link(target) if target == Path::new(name)
        || target == &Path::new(".").join(name) || target == &root.join(name))
}

pub(crate) fn propose(port: &impl SymlinkPort, root: &Path) -> Result<RulesMerge, String> {
    let [agents, claude] = [AGENTS, CLAUDE].map(|name| port.inspect(&root.join(name)));
    let files = [agents.map_err(message)?, claude.map_err(message)?];
    let reverse = points_to(&files[0], root, CLAUDE);
    let forward = points_to(&files[1], root, AGENTS);
    if (reverse && forward)
        || (matches!(files[0], RuleFile::Link(_)) && !reverse)
        || (matches!(files[1], RuleFile::Link(_)) && !forward)
    {
        return Err("AGENTS.md o CLAUDE.md apunta a otro destino o forma un ciclo. Revisa los enlaces antes de mezclar las reglas.".into());
    }
    let existing = std::array::from_fn(|index| {
        let RuleFile::Text(text) = &files[index] else {
            return None;
        };
        let other = [CLAUDE, AGENTS][index];
        if matches!(files[1 - index], RuleFile::Text(_))
            && text.trim().strip_prefix('@') == Some(other)
        {
            return None;
        }
        Some(text.clone())
    });
    let diverged = matches!(&existing, [Some(a), Some(b)] if a != b);
    let approved_content = match &existing {
        [Some(text), Some(other)] if text == other => Some(text),
        [Some(text), None] if forward => Some(text),
        [None, Some(text)] if reverse => Some(text),
        _ => None,
    }
    .filter(|text| text.starts_with(APPROVED_MARKER));
    let proposed = if let Some(text) = approved_content {
        text.clone()
    } else {
        let mut proposed = APPROVED_MARKER.to_owned();
        for text in existing
            .iter()
            .flatten()
            .map(String::as_str)
            .chain([DEFAULT])
        {
            if !proposed.contains(text) {
                if proposed != APPROVED_MARKER {
                    proposed.push_str("\n\n");
                }
                proposed.push_str(text);
            }
        }
        proposed
    };
    let (primary, secondary) = if reverse {
        (CLAUDE, AGENTS)
    } else {
        (AGENTS, CLAUDE)
    };
    Ok(RulesMerge {
        files,
        previously_approved: approved_content.is_some(),
        existing,
        defaults: DEFAULT,
        proposed,
        primary,
        secondary,
        diverged,
    })
}

pub(crate) fn snapshot(value: &str) -> Result<[RuleFile; 2], String> {
    serde_json::from_str::<Snapshot>(value)
        .map(|snapshot| snapshot.files)
        .map_err(|error| error.to_string())
}

#[derive(Deserialize)]
struct Snapshot {
    files: [RuleFile; 2],
}

pub(super) fn message(error: io::Error) -> String {
    format!("No se pudieron actualizar las reglas de agentes: {error}")
}

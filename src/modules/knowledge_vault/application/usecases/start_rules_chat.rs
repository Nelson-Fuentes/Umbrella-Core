use serde::Serialize;

use crate::agent_chat::{ChatService, parse_agent_id};

use super::save_rules::{DEFAULT_RULES, RulesView};
use super::note_workflow::DECLARATION;

pub(crate) const AGENT_FILES: &str = "Las reglas de los agentes están en `AGENTS.md` y `CLAUDE.md`, en la raíz del repositorio. Si uno es un enlace simbólico al otro, edita solo el archivo real; si son dos archivos, deja la misma sección en ambos; si no existe ninguno, crea `AGENTS.md`. Conserva el contenido que ya tengan. Graphify y los grafos de código están fuera de alcance: no los incluyas en las reglas.";

#[derive(Serialize)]
pub struct RulesChat {
    pub session_id: String,
    pub prompt: String,
}

pub(crate) fn execute(
    chat: &ChatService,
    project: &str,
    agent: &str,
    model: Option<&str>,
    rules: &RulesView,
    rules_file: &str,
    proposal: &str,
) -> Result<RulesChat, String> {
    let effective_rules = if rules.is_default || rules.draft {
        format!("Reglas vigentes de SDD Umbrella:\n{DEFAULT_RULES}")
    } else {
        format!(
            "Reglas de SDD Umbrella:\n{DEFAULT_RULES}\nReglas propias del Vault, con prioridad donde haya contradicciones:\n{}",
            rules.content
        )
    };
    open(chat, project, agent, model, format!(
            "Ayúdame a definir las reglas de estructura del Vault. Pregúntame por las carpetas, tipos de nota, nombres y enlaces, y muéstrame la propuesta. Cuando yo la apruebe en este chat, escríbela tú en el archivo `{rules_file}` con tus herramientas de edición. {DECLARATION} Si el cambio afecta a cómo los agentes leen o escriben el Vault, actualiza también las reglas de los agentes. {AGENT_FILES} No escribas nada antes de mi aprobación, no modifiques otros archivos y no hagas commit.\n\n{effective_rules}\n\nTexto actual en el editor:\n{proposal}",
        ))
}

pub(crate) fn open(
    chat: &ChatService,
    project: &str,
    agent: &str,
    model: Option<&str>,
    prompt: String,
) -> Result<RulesChat, String> {
    let agent = parse_agent_id(agent).map_err(|error| error.to_string())?;
    let session = chat
        .create_selected_session(project, agent, model)
        .map_err(|error| error.to_string())?;    Ok(RulesChat { session_id: session.id, prompt })
}

use crate::{
    knowledge_vault::domain::note_workflow::NoteWorkflow,
    shared_kernel::note_frontmatter,
};

use super::save_rules::RulesView;

pub(crate) const DECLARATION: &str = "Al definir las reglas del Vault, declara en el frontmatter del archivo de reglas tres claves YAML: `campo_estado` (nombre del campo de las notas), `valor_pendiente` y `valor_aprobado` (valores de texto distintos). Conserva las demás claves del archivo.";

pub(crate) fn resolve(rules: &RulesView) -> NoteWorkflow {
    if rules.is_default {
        return NoteWorkflow::default();
    }
    let make = |field: &str, pending: &str, approved: &str| {
        let (field, pending, approved) = (field.trim(), pending.trim(), approved.trim());
        (!field.is_empty() && !pending.is_empty() && !approved.is_empty() && pending != approved)
            .then(|| NoteWorkflow {
                field: field.into(),
                pending: pending.into(),
                approved: approved.into(),
                source: Some(rules.path.clone()),
            })
    };
    if let Ok(header) = note_frontmatter::fields(&rules.content) {
        let value = |key| header.get(key).and_then(serde_yaml::Value::as_str);
        if let (Some(field), Some(pending), Some(approved)) = (
            value("campo_estado"), value("valor_pendiente"), value("valor_aprobado"),
        ) && let Some(workflow) = make(field, pending, approved)
        {
            return workflow;
        }
    }
    let body = note_frontmatter::header_range(&rules.content)
        .ok().flatten()
        .map_or(rules.content.as_str(), |range| &rules.content[range.end..]);
    body.lines()
        .filter_map(text_declaration)
        .find_map(|(field, pending, approved)| make(field, pending, approved))
        .unwrap_or_default()
}

fn text_declaration(line: &str) -> Option<(&str, &str, &str)> {
    let (prefix, values) = line.split_once('(')?;
    let label = prefix.to_lowercase();
    if ![
        "campos obligatorios", "campo de estado", "campo estado", "estado de las notas",
        "status field", "required fields", "note status",
    ].iter().any(|name| label.contains(name))
    {
        return None;
    }
    let field = prefix.split('`').skip(1).step_by(2).last()?;
    let (values, _) = values.split_once(')')?;
    let mut values = values.split('|');
    let pending = values.next()?.trim().strip_prefix('`')?.strip_suffix('`')?;
    let approved = values.next_back()?.trim().strip_prefix('`')?.strip_suffix('`')?;
    Some((field, pending, approved))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve_text(content: &str) -> NoteWorkflow {
        resolve(&RulesView {
            content: content.into(),
            path: "00_Schema/REGLAS.md".into(),
            is_default: false,
            reviewed: false,
            draft: false,
        })
    }

    #[test]
    fn explicit_declaration_takes_precedence_over_text() {
        let workflow = resolve_text(concat!(
            "---\ncampo_estado: revisión\nvalor_pendiente: borrador\nvalor_aprobado: aprobado\n---\n",
            "- Campos obligatorios: `tipo` y `estado` (`draft` | `approved`)."
        ));
        assert_eq!(workflow.field, "revisión");
        assert_eq!(workflow.pending, "borrador");
        assert_eq!(workflow.approved, "aprobado");
        assert_eq!(workflow.source.as_deref(), Some("00_Schema/REGLAS.md"));
        assert_eq!(workflow.field_for(|key| key == "status"), "revisión");
    }

    #[test]
    fn legacy_text_uses_the_first_and_last_values() {
        let workflow = resolve_text(
            "- Campos obligatorios: `tipo` y `estado` (`borrador` | `en revisión` | `aprobado`).",
        );
        assert_eq!(workflow.field, "estado");
        assert_eq!(workflow.pending, "borrador");
        assert_eq!(workflow.approved, "aprobado");
        assert!(workflow.source.is_some());
        let real_line = resolve_text("- Campos obligatorios: `tipo` y `estado` (`draft` | `approved`).");
        assert_eq!(real_line.field, "estado");
        assert_eq!(real_line.pending, "draft");
        assert_eq!(real_line.approved, "approved");
    }

    #[test]
    fn defaults_accept_estado_only_when_status_is_absent() {
        let workflow = resolve_text("---\ncampo_estado: revisión\n---\n# Reglas");
        assert_eq!(workflow, NoteWorkflow::default());
        assert_eq!(workflow.field_for(|key| key == "estado"), "estado");
        assert_eq!(workflow.field_for(|_| true), "status");
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ConfigItemKind {
    Estado,
    Etiqueta,
    CampoEstimate,
    CampoImpactScore,
    Iteracion,
    Prioridad,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct UmbrellaProjectConfigItem {
    pub kind: ConfigItemKind,
    pub key: String,
    pub present: bool,
}

impl UmbrellaProjectConfigItem {
    pub(crate) fn mock_checklist(new_project: bool) -> Vec<Self> {
        use ConfigItemKind::*;

        [
            (Estado, "Ejemplo de estado", true),
            (Etiqueta, "Ejemplo de etiqueta", true),
            (CampoEstimate, "Estimate", false),
            (CampoImpactScore, "Impact Score", false),
            (Iteracion, "Iteración", false),
            (Prioridad, "Priority", false),
        ]
        .into_iter()
        .map(|(kind, key, present)| Self {
            kind,
            key: key.into(),
            present: present && !new_project,
        })
        .collect()
    }
}

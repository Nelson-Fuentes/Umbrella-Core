use super::super::super::domain::value_objects::config_item::{
    ConfigItemKind, UmbrellaProjectConfigItem,
};

#[derive(Debug)]
pub struct ConfigItemView {
    pub kind: String,
    pub key: String,
    pub present: bool,
}

impl From<UmbrellaProjectConfigItem> for ConfigItemView {
    fn from(item: UmbrellaProjectConfigItem) -> Self {
        let kind = match item.kind {
            ConfigItemKind::Estado => "estado",
            ConfigItemKind::Etiqueta => "etiqueta",
            ConfigItemKind::CampoEstimate => "campo_estimate",
            ConfigItemKind::CampoImpactScore => "campo_impact_score",
            ConfigItemKind::Iteracion => "iteracion",
            ConfigItemKind::Prioridad => "prioridad",
        };

        Self {
            kind: kind.into(),
            key: item.key,
            present: item.present,
        }
    }
}

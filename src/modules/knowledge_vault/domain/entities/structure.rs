use std::{collections::BTreeMap, path::PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EstructuraDetectada {
    pub carpetas: BTreeMap<String, u64>,
    pub estados: ConteoEstados,
    pub convencion_enlaces: Option<String>,
    pub convencion_nombres: Option<String>,
    pub reglas_encontradas: Vec<PathBuf>,
    pub es_obsidian_valido: bool,
    pub muestreo: Muestreo,
    #[serde(with = "time::serde::rfc3339::option")]
    pub confirmada_en: Option<time::OffsetDateTime>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConteoEstados {
    pub approved: u64,
    pub draft: u64,
    pub sin_estado: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Muestreo {
    pub leidas: u64,
    pub total: u64,
}

pub enum ScanEvent {
    Started(String),
    Progress(EstructuraDetectada),
    Finished(EstructuraDetectada),
    Cancelled(EstructuraDetectada),
}

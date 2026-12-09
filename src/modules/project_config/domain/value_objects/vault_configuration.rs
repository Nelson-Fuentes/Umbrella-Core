use std::{collections::BTreeMap, path::PathBuf};

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VaultMode {
    Submodule,
    SameRepo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VaultOrigin {
    Existing,
    NewEmpty,
    NewTemplate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultConfig {
    pub mode: VaultMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed_submodule: Option<bool>,
    pub location: PathBuf,
    pub origin: VaultOrigin,
    pub rules_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estructura_detectada: Option<EstructuraDetectada>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EstructuraDetectada {
    pub carpetas: BTreeMap<String, u64>,
    pub estados: ConteoEstados,
    pub convencion_enlaces: Option<String>,
    pub convencion_nombres: Option<String>,
    pub reglas_encontradas: Vec<PathBuf>,
    pub es_obsidian_valido: bool,
    pub muestreo: Muestreo,
    #[serde(with = "time::serde::rfc3339")]
    pub confirmada_en: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConteoEstados {
    pub approved: u64,
    pub draft: u64,
    pub sin_estado: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Muestreo {
    pub leidas: u64,
    pub total: u64,
}

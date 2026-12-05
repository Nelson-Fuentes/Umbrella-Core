use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecognizedSubmodule {
    pub name: String,
    pub path: String,
    pub url: Option<String>,
}

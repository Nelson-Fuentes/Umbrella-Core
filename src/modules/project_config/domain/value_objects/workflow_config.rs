use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::super::ProjectConfigError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowStatus {
    pub name: String,
    pub order: usize,
    pub color_hex: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "WorkflowDocument")]
pub struct WorkflowConfig {
    statuses: Vec<WorkflowStatus>,
}

#[derive(Deserialize)]
struct WorkflowDocument {
    statuses: Vec<WorkflowStatus>,
}

impl TryFrom<WorkflowDocument> for WorkflowConfig {
    type Error = ProjectConfigError;

    fn try_from(document: WorkflowDocument) -> Result<Self, Self::Error> {
        Self::new(document.statuses)
    }
}

impl WorkflowConfig {
    pub fn new(mut statuses: Vec<WorkflowStatus>) -> Result<Self, ProjectConfigError> {
        if statuses.is_empty() {
            return Err(ProjectConfigError::EmptyWorkflow);
        }
        let mut names = HashSet::new();
        for (order, status) in statuses.iter_mut().enumerate() {
            status.name = status.name.trim().to_owned();
            if status.name.is_empty() || !names.insert(status.name.to_lowercase()) {
                return Err(ProjectConfigError::InvalidStatusName);
            }
            status.order = order;
        }
        Ok(Self { statuses })
    }

    pub fn into_statuses(self) -> Vec<WorkflowStatus> {
        self.statuses
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(name: &str) -> WorkflowStatus {
        WorkflowStatus {
            name: name.into(),
            order: 20,
            color_hex: None,
        }
    }

    #[test]
    fn rejects_empty_blank_and_duplicate_names() {
        assert_eq!(
            WorkflowConfig::new(vec![]),
            Err(ProjectConfigError::EmptyWorkflow)
        );
        for statuses in [vec![status(" ")], vec![status(" Listo "), status("lIsTo")]] {
            assert_eq!(
                WorkflowConfig::new(statuses),
                Err(ProjectConfigError::InvalidStatusName)
            );
        }
        assert!(serde_json::from_str::<WorkflowConfig>(r#"{"statuses":[]}"#).is_err());
    }

    #[test]
    fn trims_names_and_assigns_sequential_order() {
        let statuses = WorkflowConfig::new(vec![status(" Listo "), status("Hecho")])
            .unwrap()
            .into_statuses();
        assert_eq!(statuses[0].name, "Listo");
        assert_eq!([statuses[0].order, statuses[1].order], [0, 1]);
    }
}

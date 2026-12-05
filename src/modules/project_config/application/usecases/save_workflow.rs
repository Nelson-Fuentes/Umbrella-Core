use super::super::{
    ProjectConfigService,
    dto::project_config_views::{ProjectConfigView, WorkflowStatusInput, WorkflowView},
};
use super::load_project_configuration::view;
use crate::project_config::domain::{
    ProjectConfigError,
    entities::project_configuration::ConfigurationSnapshot,
    value_objects::workflow_config::{WorkflowConfig, WorkflowStatus},
};

pub(super) fn default_workflow() -> WorkflowConfig {
    let names = [
        "Especificado",
        "Planificando",
        "Planificado",
        "Implementando",
        "Implementado",
        "En Revisión",
        "Con Observaciones",
        "Done",
    ];
    WorkflowConfig::new(
        names
            .into_iter()
            .enumerate()
            .map(|(order, name)| WorkflowStatus {
                name: name.into(),
                order,
                color_hex: None,
            })
            .collect(),
    )
    .expect("the SDD Umbrella workflow has distinct names")
}

impl ProjectConfigService {
    pub fn get_default_umbrella_workflow(&self) -> WorkflowView {
        WorkflowView {
            statuses: default_workflow()
                .into_statuses()
                .into_iter()
                .map(Into::into)
                .collect(),
        }
    }

    pub async fn save_workflow(
        &self,
        project_id: &str,
        statuses: Vec<WorkflowStatusInput>,
    ) -> Result<ProjectConfigView, ProjectConfigError> {
        let project = self.known_project(project_id)?;
        let mut config = self.editable_configuration(&project).await?;
        config.workflow = workflow_from_input(statuses)?;
        Ok(view(project, ConfigurationSnapshot::from_config(config)))
    }
}

pub(super) fn workflow_from_input(
    statuses: Vec<WorkflowStatusInput>,
) -> Result<WorkflowConfig, ProjectConfigError> {
    WorkflowConfig::new(
        statuses
            .into_iter()
            .enumerate()
            .map(|(order, status)| WorkflowStatus {
                name: status.name,
                order,
                color_hex: status.color_hex,
            })
            .collect(),
    )
}

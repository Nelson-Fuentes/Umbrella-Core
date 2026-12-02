use super::super::super::domain::{
    entities::{project::Project, project_group::ProjectGroup},
    enums::project_status::ProjectStatus,
    errors::WorkspaceError,
};
use super::{ProjectGroupView, ProjectView, WorkspaceErrorView};
use time::format_description::well_known::Rfc3339;

pub(crate) fn project_view(project: Project) -> Result<ProjectView, WorkspaceError> {
    Ok(ProjectView {
        id: project.id.as_str().into(),
        name: project.name,
        description: project.description,
        last_activity: project
            .last_activity
            .format(&Rfc3339)
            .map_err(|_| WorkspaceError::InvalidData)?,
        status: match project.status {
            ProjectStatus::Active => "active",
            ProjectStatus::Paused => "paused",
            ProjectStatus::Archived => "archived",
        }
        .into(),
    })
}

pub(crate) fn group_view(group: ProjectGroup) -> Result<ProjectGroupView, WorkspaceError> {
    Ok(ProjectGroupView {
        id: group.id,
        name: group.name,
        projects: group
            .projects
            .into_iter()
            .map(project_view)
            .collect::<Result<_, _>>()?,
    })
}

impl From<WorkspaceError> for WorkspaceErrorView {
    fn from(error: WorkspaceError) -> Self {
        Self {
            code: match error {
                WorkspaceError::Unauthenticated => "unauthenticated",
                WorkspaceError::NotFound => "not_found",
                WorkspaceError::InvalidData => "internal",
            }
            .into(),
            message: error.to_string(),
        }
    }
}

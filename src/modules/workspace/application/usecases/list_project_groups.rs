use super::super::super::domain::errors::WorkspaceError;
use super::super::dto::{ProjectGroupView, WorkspaceErrorView, mappers::group_view};
use super::ProjectQueries;

impl ProjectQueries {
    pub(super) async fn list_groups(&self) -> Result<Vec<ProjectGroupView>, WorkspaceErrorView> {
        let user = self
            .users
            .current_user()
            .await
            .ok_or(WorkspaceError::Unauthenticated)?;
        let mut groups = self.projects.list_groups(user);
        for group in &mut groups {
            group
                .projects
                .sort_by_key(|project| std::cmp::Reverse(project.last_activity));
        }
        Ok(groups
            .into_iter()
            .map(group_view)
            .collect::<Result<_, _>>()?)
    }
}

use super::super::super::domain::{enums::project_status::ProjectStatus, errors::WorkspaceError};
use super::super::dto::{ProjectPageView, mappers::project_view};
use super::ProjectQueries;

impl ProjectQueries {
    pub(super) async fn list_project_page(
        &self,
        umbrella_project_id: &str,
        group: &str,
        cursor: Option<&str>,
        search_term: Option<&str>,
    ) -> Result<ProjectPageView, WorkspaceError> {
        self.users
            .current_user()
            .await
            .ok_or(WorkspaceError::Unauthenticated)?;

        let group = match group {
            "agregado" => ProjectStatus::Agregado,
            "pendiente_de_agregar" => ProjectStatus::PendienteDeAgregar,
            _ => return Err(WorkspaceError::InvalidData),
        };
        let search_term = search_term.map(str::trim).filter(|term| !term.is_empty());
        let page = self
            .projects
            .list_projects(umbrella_project_id, group, cursor, search_term)
            .await?;
        let items = page
            .items
            .into_iter()
            .map(project_view)
            .collect::<Result<_, _>>()?;

        Ok(ProjectPageView {
            items,
            next_cursor: page.next_cursor,
            has_more: page.has_more,
        })
    }
}

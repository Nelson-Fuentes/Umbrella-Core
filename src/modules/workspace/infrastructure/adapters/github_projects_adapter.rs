use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::super::super::domain::{
    entities::project::{Project, ProjectVisibility},
    enums::{availability::Availability, project_status::ProjectStatus},
    ports::github_projects_port::{GithubProject, GithubProjectsPort},
    repositories::project_repository::{ProjectFailureKind, ProjectPage, matches_search},
    value_objects::config_item::UmbrellaProjectConfigItem,
};
use super::super::datasources::github_projects_graphql_datasource::{
    GithubProjectsGraphqlDatasource, GraphqlFailure, PageInfo, ProjectNode,
};
use crate::shared_kernel::ProjectId;

pub(crate) struct GithubProjectsAdapter(pub GithubProjectsGraphqlDatasource);

#[derive(Serialize, Deserialize)]
enum Cursor {
    Viewer(Option<String>),
    Organizations(Option<String>),
    Organization {
        login: String,
        organization_cursor: String,
        project_cursor: Option<String>,
    },
}

#[async_trait]
impl GithubProjectsPort for GithubProjectsAdapter {
    async fn list(
        &self,
        cursor: Option<&str>,
        search_term: Option<&str>,
    ) -> Result<ProjectPage, ProjectFailureKind> {
        let cursor: Cursor = cursor.map(serde_json::from_str)
            .transpose()
            .map_err(|_| ProjectFailureKind::InvalidData)?
            .unwrap_or(Cursor::Viewer(None));

        let (page, next) = match cursor {
            Cursor::Viewer(after) => {
                let page = self.0.viewer_projects(after.as_deref()).await?;
                let next = match next_cursor(&page.page_info)? {
                    Some(cursor) => Cursor::Viewer(Some(cursor)),
                    None => Cursor::Organizations(None),
                };
                (page, next)
            }
            Cursor::Organizations(after) => {
                let Some((login, cursor)) = self.0.next_organization(after.as_deref()).await?
                else {
                    return Ok(ProjectPage {
                        items: Vec::new(),
                        next_cursor: None,
                        has_more: false,
                    });
                };
                let page = self.0.owner_projects(&login, None).await?;
                let next = organization_next(login, cursor, &page.page_info)?;
                (page, next)
            }
            Cursor::Organization { login, organization_cursor, project_cursor } => {
                let page = self.0.owner_projects(&login, project_cursor.as_deref()).await?;
                let next = organization_next(login, organization_cursor, &page.page_info)?;
                (page, next)
            }
        };

        let items = page.nodes.into_iter().flatten()
            .filter(|node| node.viewer_can_update && matches_search(&node.title, search_term))
            .map(project)
            .collect::<Result<_, _>>()?;

        let next = match next {
            Cursor::Organizations(after) => self.0.next_organization(after.as_deref()).await?
                .map(|(login, organization_cursor)| Cursor::Organization {
                    login,
                    organization_cursor,
                    project_cursor: None,
                }),
            next => Some(next),
        };
        let next_cursor = next.as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|_| ProjectFailureKind::InvalidData)?;

        Ok(ProjectPage {
            items,
            has_more: next_cursor.is_some(),
            next_cursor,
        })
    }

    async fn resolve(&self, id: &ProjectId) -> Result<Option<GithubProject>, ProjectFailureKind> {
        self.0.resolve(id.as_str()).await?
            .map(|node| {
                let can_administer = node.viewer_can_update;
                Ok(GithubProject {
                    project: project(node)?,
                    can_administer,
                })
            })
            .transpose()
    }

    async fn create(&self, title: &str, owner: &str) -> Result<Project, ProjectFailureKind> {
        let owner_id = self.0.owner_id(owner).await?;
        let normalized_title = title.trim().to_lowercase();
        let mut cursor = None;

        loop {
            let page = self.0.owner_projects(owner, cursor.as_deref()).await?;
            if page.nodes.into_iter().flatten().any(|node| {
                node.title.trim().to_lowercase() == normalized_title
            }) {
                return Err(ProjectFailureKind::TituloDuplicado);
            }

            cursor = next_cursor(&page.page_info)?;
            if cursor.is_none() {
                break;
            }
        }

        project(self.0.create(&owner_id, title).await?)
    }

    async fn read_configuration(
        &self,
        _id: &ProjectId,
    ) -> Result<Vec<UmbrellaProjectConfigItem>, ProjectFailureKind> {
        Ok(UmbrellaProjectConfigItem::mock_checklist(false))
    }

    async fn apply_configuration(
        &self,
        _id: &ProjectId,
        _items: &[UmbrellaProjectConfigItem],
    ) -> Result<(), ProjectFailureKind> {
        // La configuración canónica se definirá en una especificación posterior.
        Ok(())
    }
}

fn next_cursor(page: &PageInfo) -> Result<Option<String>, ProjectFailureKind> {
    if page.has_next_page {
        page.end_cursor.clone().map(Some).ok_or(ProjectFailureKind::InvalidData)
    } else {
        Ok(None)
    }
}

fn organization_next(
    login: String,
    organization_cursor: String,
    page: &PageInfo,
) -> Result<Cursor, ProjectFailureKind> {
    Ok(match next_cursor(page)? {
        Some(project_cursor) => Cursor::Organization {
            login,
            organization_cursor,
            project_cursor: Some(project_cursor),
        },
        None => Cursor::Organizations(Some(organization_cursor)),
    })
}

fn project(node: ProjectNode) -> Result<Project, ProjectFailureKind> {
    Ok(Project {
        node_id: ProjectId::new(node.id).map_err(|_| ProjectFailureKind::InvalidData)?,
        title: node.title,
        owner: node.owner.login,
        number: node.number,
        visibility: if node.public { ProjectVisibility::Publico } else { ProjectVisibility::Privado },
        html_url: node.url,
        status: ProjectStatus::PendienteDeAgregar,
        availability: Availability::Disponible,
        added_at: None,
        description: node.short_description.unwrap_or_default(),
        last_activity: OffsetDateTime::parse(&node.updated_at, &Rfc3339)
            .map_err(|_| ProjectFailureKind::InvalidData)?,
    })
}

impl From<GraphqlFailure> for ProjectFailureKind {
    fn from(error: GraphqlFailure) -> Self {
        match error {
            GraphqlFailure::NotFound => Self::NotFound,
            GraphqlFailure::Unauthenticated => Self::Unauthenticated,
            GraphqlFailure::Forbidden => Self::SinPermisos,
            GraphqlFailure::Connection => Self::ErrorConexion,
            GraphqlFailure::InvalidResponse => Self::InvalidData,
        }
    }
}

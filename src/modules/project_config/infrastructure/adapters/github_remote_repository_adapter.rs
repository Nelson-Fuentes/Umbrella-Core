use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{Method, Response, StatusCode};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use super::super::datasources::github_rest_datasource::GithubRestDatasource as Rest;
use crate::project_config::domain::{
    ProjectConfigError,
    entities::project_configuration::{ConfigurationSnapshot, ProjectConfiguration},
    enums::RepositoryVisibility,
    ports::remote_repository_port::RemoteRepositoryPort,
    value_objects::repository_ref::{RepositoryOrigin, RepositoryRef},
};

pub struct GithubRemoteRepositoryAdapter(pub Rest);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Organization {
    login: String,
    viewer_can_create_repositories: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OrganizationPage {
    nodes: Vec<Option<Organization>>,
    page_info: PageInfo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

#[derive(Deserialize)]
struct DestinationViewer {
    login: String,
    organizations: OrganizationPage,
}

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
struct Owner {
    login: String,
}

#[derive(Deserialize)]
struct Permissions {
    admin: bool,
}

#[derive(Deserialize)]
struct GithubRepository {
    owner: Owner,
    name: String,
    private: bool,
    permissions: Option<Permissions>,
}

impl GithubRepository {
    fn has_admin(&self) -> bool {
        self.permissions
            .as_ref()
            .is_some_and(|permissions| permissions.admin)
    }

    fn reference(self, origin: RepositoryOrigin) -> RepositoryRef {
        RepositoryRef {
            provider: "github".into(),
            owner: self.owner.login,
            name: self.name,
            visibility: if self.private {
                RepositoryVisibility::Private
            } else {
                RepositoryVisibility::Public
            },
            origin,
        }
    }
}

#[derive(Deserialize)]
struct Contents {
    sha: String,
    content: String,
    encoding: String,
}

impl Contents {
    fn decode(&self) -> Result<Vec<u8>, ProjectConfigError> {
        if self.encoding != "base64" {
            return Err(ProjectConfigError::InvalidConfiguration);
        }
        let encoded: String = self
            .content
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        STANDARD
            .decode(encoded)
            .map_err(|_| ProjectConfigError::InvalidConfiguration)
    }

    fn snapshot(&self) -> Result<ConfigurationSnapshot, ProjectConfigError> {
        let document: serde_json::Value = serde_json::from_slice(&self.decode()?)
            .map_err(|_| ProjectConfigError::InvalidConfiguration)?;
        let version = document["schema_version"].as_u64();
        Ok(ConfigurationSnapshot::from_read(
            version,
            serde_json::from_value(document).ok(),
        ))
    }
}

#[derive(Serialize)]
struct WriteContents<'a> {
    message: &'static str,
    content: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    sha: Option<&'a str>,
}

const CONFIG_PATH: &[&str] = &[".umbrella", "config.json"];
const MAX_CONFLICT_RETRIES: usize = 3;

impl GithubRemoteRepositoryAdapter {
    fn check_repository_response(
        response: &Response,
        not_found: ProjectConfigError,
    ) -> Result<(), ProjectConfigError> {
        if response.status() == StatusCode::NOT_FOUND {
            let missing_scope = response
                .headers()
                .get("x-oauth-scopes")
                .and_then(|value| value.to_str().ok())
                .is_some_and(|scopes| !scopes.split(',').any(|scope| scope.trim() == "repo"));
            return Err(if missing_scope {
                ProjectConfigError::RepositoryScopeRequired
            } else {
                not_found
            });
        }
        Rest::check(response)
    }

    async fn has_no_branches(
        &self,
        token: &str,
        owner: &str,
        name: &str,
    ) -> Result<bool, ProjectConfigError> {
        let request = self
            .0
            .request(token, Method::GET, &["repos", owner, name, "branches"])?
            .query(&[("per_page", 1)]);
        let response = Rest::send(request).await?;
        Self::check_repository_response(&response, ProjectConfigError::RemoteRepositoryNotFound)?;
        let branches: Vec<serde_json::Value> = Rest::json(response).await?;
        Ok(branches.is_empty())
    }

    async fn contents(
        &self,
        token: &str,
        owner: &str,
        name: &str,
        file: &[&str],
    ) -> Result<Option<Contents>, ProjectConfigError> {
        let mut path = vec!["repos", owner, name, "contents"];
        path.extend_from_slice(file);
        let response = Rest::send(self.0.request(token, Method::GET, &path)?).await?;
        if response.status() == StatusCode::NOT_FOUND {
            // Contents also returns 404 for an inaccessible repository.
            let repository = Rest::send(self.0.request(
                token,
                Method::GET,
                &["repos", owner, name],
            )?)
            .await?;
            Self::check_repository_response(
                &repository,
                ProjectConfigError::RemoteRepositoryNotFound,
            )?;
            return Ok(None);
        }
        if response.status() == StatusCode::CONFLICT
            && self.has_no_branches(token, owner, name).await?
        {
            return Ok(None);
        }
        Rest::json(response).await.map(Some)
    }
}

#[async_trait]
impl RemoteRepositoryPort for GithubRemoteRepositoryAdapter {
    async fn clone_token(&self) -> Result<String, ProjectConfigError> {
        self.0.token().await
    }

    async fn list_destination_owners(&self) -> Result<Vec<String>, ProjectConfigError> {
        const QUERY: &str = "query($after: String) {
          viewer { login organizations(first: 100, after: $after) {
            nodes { login viewerCanCreateRepositories }
            pageInfo { hasNextPage endCursor }
          } }
        }";
        let token = self.0.token().await?;
        let mut after: Option<String> = None;
        let mut owners = Vec::new();
        let mut seen_owners = HashSet::new();
        let mut seen_cursors = HashSet::new();
        loop {
            let request = self
                .0
                .request(&token, Method::POST, &["graphql"])?
                .json(&serde_json::json!({"query": QUERY, "variables": {"after": after}}));
            let response: serde_json::Value = Rest::json(Rest::send(request).await?).await?;
            if response.get("errors").is_some() {
                return Err(ProjectConfigError::RemoteUnavailable);
            }
            let viewer: DestinationViewer =
                serde_json::from_value(response["data"]["viewer"].clone())
                    .map_err(|_| ProjectConfigError::RemoteUnavailable)?;
            if owners.is_empty() {
                seen_owners.insert(viewer.login.to_ascii_lowercase());
                owners.push(viewer.login);
            }
            owners.extend(
                viewer
                    .organizations
                    .nodes
                    .into_iter()
                    .flatten()
                    .filter(|org| org.viewer_can_create_repositories)
                    .filter(|org| seen_owners.insert(org.login.to_ascii_lowercase()))
                    .map(|org| org.login),
            );
            let page = viewer.organizations.page_info;
            if !page.has_next_page {
                return Ok(owners);
            }
            after = Some(
                page.end_cursor
                    .filter(|cursor| seen_cursors.insert(cursor.clone()))
                    .ok_or(ProjectConfigError::RemoteUnavailable)?,
            );
        }
    }

    async fn is_empty(&self, repository: &RepositoryRef) -> Result<bool, ProjectConfigError> {
        let token = self.0.token().await?;
        self.has_no_branches(&token, &repository.owner, &repository.name)
            .await
    }

    async fn list_admin(&self) -> Result<Vec<RepositoryRef>, ProjectConfigError> {
        let token = self.0.token().await?;
        let mut result = Vec::new();
        for page in 1.. {
            let request = self
                .0
                .request(&token, Method::GET, &["user", "repos"])?
                .query(&[("affiliation", "owner,collaborator,organization_member")])
                .query(&[("per_page", 100), ("page", page)]);
            let repositories: Vec<GithubRepository> =
                Rest::json(Rest::send(request).await?).await?;
            let last_page = repositories.len() < 100;
            result.extend(
                repositories
                    .into_iter()
                    .filter(GithubRepository::has_admin)
                    .map(|repo| repo.reference(RepositoryOrigin::ExistingRemote)),
            );
            if last_page {
                break;
            }
        }
        Ok(result)
    }

    async fn admin_repository(
        &self,
        owner: &str,
        name: &str,
    ) -> Result<RepositoryRef, ProjectConfigError> {
        let repository = self.lookup_repository(owner, name).await?;
        if !repository.has_admin() {
            return Err(ProjectConfigError::AdminRequired);
        }
        Ok(repository.reference(RepositoryOrigin::ExistingRemote))
    }

    async fn repository(
        &self,
        owner: &str,
        name: &str,
    ) -> Result<RepositoryRef, ProjectConfigError> {
        Ok(self
            .lookup_repository(owner, name)
            .await?
            .reference(RepositoryOrigin::ExistingRemote))
    }

    async fn create(
        &self,
        owner: &str,
        name: &str,
        visibility: RepositoryVisibility,
        initialize: bool,
    ) -> Result<RepositoryRef, ProjectConfigError> {
        let token = self.0.token().await?;
        let existing = Rest::send(
            self.0
                .request(&token, Method::GET, &["repos", owner, name])?,
        )
        .await?;
        match existing.status() {
            StatusCode::NOT_FOUND => {}
            status if status.is_success() => return Err(ProjectConfigError::NombreDuplicado),
            _ => Rest::check(&existing)?,
        }
        let account: Owner =
            Rest::json(Rest::send(self.0.request(&token, Method::GET, &["user"])?).await?).await?;
        let path = if account.login.eq_ignore_ascii_case(owner) {
            vec!["user", "repos"]
        } else {
            vec!["orgs", owner, "repos"]
        };
        let response = Rest::send(self.0.request(&token, Method::POST, &path)?.json(&serde_json::json!({
            "name": name, "private": visibility == RepositoryVisibility::Private, "auto_init": initialize
        }))).await?;
        if response.status() == StatusCode::UNPROCESSABLE_ENTITY {
            let validation: serde_json::Value = response
                .json()
                .await
                .map_err(|_| ProjectConfigError::RemoteStatus(422))?;
            let duplicate = validation["errors"].as_array().is_some_and(|errors| {
                errors.iter().any(|error| {
                    error["field"] == "name"
                        && (error["code"] == "already_exists"
                            || error["message"]
                                .as_str()
                                .is_some_and(|message| message.contains("already exists")))
                })
            });
            return Err(if duplicate {
                ProjectConfigError::NombreDuplicado
            } else {
                ProjectConfigError::RemoteStatus(422)
            });
        }
        Self::check_repository_response(&response, ProjectConfigError::RemoteRepositoryNotFound)?;
        let repository: GithubRepository = Rest::json(response).await?;
        Ok(repository.reference(RepositoryOrigin::CreatedRemote))
    }

    async fn read_configuration(
        &self,
        owner: &str,
        name: &str,
    ) -> Result<ConfigurationSnapshot, ProjectConfigError> {
        let token = self.0.token().await?;
        match self.contents(&token, owner, name, CONFIG_PATH).await? {
            Some(file) => file.snapshot(),
            None => Ok(ConfigurationSnapshot::from_read(None, None)),
        }
    }

    async fn write_configuration(
        &self,
        config: &ProjectConfiguration,
    ) -> Result<(), ProjectConfigError> {
        let token = self.0.token().await?;
        let repo = &config.specs_repository;
        let json = serde_json::to_vec_pretty(config)
            .map_err(|_| ProjectConfigError::InvalidConfiguration)?;
        let encoded = STANDARD.encode(json);
        let mut path = vec!["repos", &repo.owner, &repo.name, "contents"];
        path.extend_from_slice(CONFIG_PATH);
        for attempt in 0..=MAX_CONFLICT_RETRIES {
            let current = self
                .contents(&token, &repo.owner, &repo.name, CONFIG_PATH)
                .await?;
            if let Some(file) = &current {
                file.snapshot()?.ensure_writable()?;
            }
            let response = Rest::send(self.0.request(&token, Method::PUT, &path)?.json(
                &WriteContents {
                    message: "Update Umbrella project configuration",
                    content: &encoded,
                    sha: current.as_ref().map(|file| file.sha.as_str()),
                },
            ))
            .await?;
            if response.status() != StatusCode::CONFLICT || attempt == MAX_CONFLICT_RETRIES {
                let result = Self::check_repository_response(
                    &response,
                    ProjectConfigError::RemoteContentsNotWritable,
                );
                if result == Err(ProjectConfigError::RemoteContentsNotWritable) {
                    let repository = Rest::send(self.0.request(
                        &token,
                        Method::GET,
                        &["repos", &repo.owner, &repo.name],
                    )?)
                    .await?;
                    Self::check_repository_response(
                        &repository,
                        ProjectConfigError::RemoteRepositoryNotFound,
                    )?;
                }
                return result;
            }
        }
        unreachable!("the final attempt returns its response")
    }

    async fn read_gitmodules(
        &self,
        repository: &RepositoryRef,
    ) -> Result<Option<String>, ProjectConfigError> {
        let token = self.0.token().await?;
        self.contents(
            &token,
            &repository.owner,
            &repository.name,
            &[".gitmodules"],
        )
        .await?
        .map(|file| {
            String::from_utf8(file.decode()?).map_err(|_| ProjectConfigError::InvalidConfiguration)
        })
        .transpose()
    }
}

impl GithubRemoteRepositoryAdapter {
    async fn lookup_repository(
        &self,
        owner: &str,
        name: &str,
    ) -> Result<GithubRepository, ProjectConfigError> {
        let token = self.0.token().await?;
        let response = Rest::send(
            self.0
                .request(&token, Method::GET, &["repos", owner, name])?,
        )
        .await?;
        Self::check_repository_response(&response, ProjectConfigError::RemoteRepositoryNotFound)?;
        Rest::json(response).await
    }
}

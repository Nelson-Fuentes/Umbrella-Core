use std::sync::Arc;

use reqwest::{Client, StatusCode};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use super::super::super::domain::ports::session_token_port::SessionTokenPort;

const PROJECT_FIELDS: &str = "
    id title number public url shortDescription updatedAt viewerCanUpdate
    owner { ... on User { login } ... on Organization { login } }
";

const PROJECT_PAGE_SIZE: i32 = 30;

#[derive(Clone)]
pub(crate) struct GithubProjectsGraphqlDatasource {
    client: Client,
    tokens: Arc<dyn SessionTokenPort>,
}

#[derive(Debug)]
pub(crate) enum GraphqlFailure {
    NotFound,
    Unauthenticated,
    Forbidden,
    Connection,
    InvalidResponse,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProjectNode {
    pub id: String,
    pub title: String,
    pub number: i32,
    pub public: bool,
    pub url: String,
    pub short_description: Option<String>,
    pub updated_at: String,
    pub viewer_can_update: bool,
    pub owner: OwnerNode,
}

#[derive(Deserialize)]
pub(crate) struct OwnerNode {
    pub login: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProjectConnection {
    pub nodes: Vec<Option<ProjectNode>>,
    pub page_info: PageInfo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PageInfo {
    pub end_cursor: Option<String>,
    pub has_next_page: bool,
}

#[derive(Deserialize)]
struct GraphqlResponse {
    data: Option<Value>,
    #[serde(default)]
    errors: Vec<GraphqlError>,
}

#[derive(Deserialize)]
struct GraphqlError {
    #[serde(rename = "type")]
    kind: Option<String>,
}

impl GithubProjectsGraphqlDatasource {
    pub(crate) fn new(client: Client, tokens: Arc<dyn SessionTokenPort>) -> Self {
        Self { client, tokens }
    }

    pub(crate) async fn viewer_projects(
        &self,
        cursor: Option<&str>,
    ) -> Result<ProjectConnection, GraphqlFailure> {
        let query = format!(
            "query($first: Int!, $after: String) {{
                viewer {{
                    projectsV2(first: $first, after: $after) {{
                        nodes {{ {PROJECT_FIELDS} }}
                        pageInfo {{ endCursor hasNextPage }}
                    }}
                }}
            }}"
        );
        self.execute(
            &query,
            json!({ "first": PROJECT_PAGE_SIZE, "after": cursor }),
            "/viewer/projectsV2",
        )
        .await
    }

    pub(crate) async fn next_organization(
        &self,
        cursor: Option<&str>,
    ) -> Result<Option<(String, String)>, GraphqlFailure> {
        #[derive(Deserialize)]
        struct OrganizationConnection {
            edges: Vec<OrganizationEdge>,
        }

        #[derive(Deserialize)]
        struct OrganizationEdge {
            cursor: String,
            node: OwnerNode,
        }

        let page: OrganizationConnection = self
            .execute(
                "query($after: String) {
                    viewer {
                        organizations(first: 1, after: $after) {
                            edges { cursor node { login } }
                        }
                    }
                }",
                json!({ "after": cursor }),
                "/viewer/organizations",
            )
            .await?;
        Ok(page.edges.into_iter().next().map(|edge| (edge.node.login, edge.cursor)))
    }

    pub(crate) async fn owner_projects(
        &self,
        login: &str,
        cursor: Option<&str>,
    ) -> Result<ProjectConnection, GraphqlFailure> {
        let selection = format!(
            "projectsV2(first: $first, after: $after) {{
                nodes {{ {PROJECT_FIELDS} }}
                pageInfo {{ endCursor hasNextPage }}
            }}"
        );
        let query = format!(
            "query($login: String!, $first: Int!, $after: String) {{
                repositoryOwner(login: $login) {{
                    ... on User {{ {selection} }}
                    ... on Organization {{ {selection} }}
                }}
            }}"
        );
        self.execute(
            &query,
            json!({ "login": login, "first": PROJECT_PAGE_SIZE, "after": cursor }),
            "/repositoryOwner/projectsV2",
        )
        .await
    }

    pub(crate) async fn resolve(
        &self,
        id: &str,
    ) -> Result<Option<ProjectNode>, GraphqlFailure> {
        let query = format!(
            "query($id: ID!) {{
                node(id: $id) {{
                    __typename
                    ... on ProjectV2 {{ {PROJECT_FIELDS} }}
                }}
            }}"
        );
        let node: Option<Value> = match self.execute(&query, json!({ "id": id }), "/node").await {
            Err(GraphqlFailure::NotFound) => return Ok(None),
            result => result?,
        };

        node.filter(|node| node["__typename"] == "ProjectV2")
            .map(decode)
            .transpose()
    }

    pub(crate) async fn owner_id(&self, login: &str) -> Result<String, GraphqlFailure> {
        #[derive(Deserialize)]
        struct RepositoryOwner {
            id: String,
        }

        let owner: Option<RepositoryOwner> = self
            .execute(
                "query($login: String!) { repositoryOwner(login: $login) { id } }",
                json!({ "login": login }),
                "/repositoryOwner",
            )
            .await?;
        owner.map(|owner| owner.id).ok_or(GraphqlFailure::NotFound)
    }

    pub(crate) async fn create(
        &self,
        owner_id: &str,
        title: &str,
    ) -> Result<ProjectNode, GraphqlFailure> {
        let query = format!(
            "mutation($owner: ID!, $title: String!) {{
                createProjectV2(input: {{ ownerId: $owner, title: $title }}) {{
                    projectV2 {{ {PROJECT_FIELDS} }}
                }}
            }}"
        );
        self.execute(
            &query,
            json!({ "owner": owner_id, "title": title }),
            "/createProjectV2/projectV2",
        )
        .await
    }

    pub(crate) async fn project_fields(
        &self,
        project_id: &str,
        cursor: Option<&str>,
    ) -> Result<Value, GraphqlFailure> {
        self.execute(
            "query($id: ID!, $after: String) {
                node(id: $id) {
                    ... on ProjectV2 {
                        fields(first: 30, after: $after) {
                            nodes {
                                __typename
                                ... on ProjectV2Field { id name dataType }
                                ... on ProjectV2SingleSelectField {
                                    id name options { id name }
                                }
                                ... on ProjectV2IterationField { id name }
                            }
                            pageInfo { endCursor hasNextPage }
                        }
                    }
                }
            }",
            json!({ "id": project_id, "after": cursor }),
            "/node/fields",
        )
        .await
    }

    pub(crate) async fn create_project_field(
        &self,
        input: Value,
    ) -> Result<String, GraphqlFailure> {
        self.execute(
            "mutation($input: CreateProjectV2FieldInput!) {
                createProjectV2Field(input: $input) {
                    projectV2Field {
                        ... on ProjectV2Field { id }
                        ... on ProjectV2SingleSelectField { id }
                        ... on ProjectV2IterationField { id }
                    }
                }
            }",
            json!({ "input": input }),
            "/createProjectV2Field/projectV2Field/id",
        )
        .await
    }

    pub(crate) async fn repository_labels(
        &self,
        repository_id: &str,
        cursor: Option<&str>,
    ) -> Result<Value, GraphqlFailure> {
        self.execute(
            "query($id: ID!, $after: String) {
                node(id: $id) {
                    ... on Repository {
                        labels(first: 30, after: $after) {
                            nodes { id name color }
                            pageInfo { endCursor hasNextPage }
                        }
                    }
                }
            }",
            json!({ "id": repository_id, "after": cursor }),
            "/node/labels",
        )
        .await
    }

    pub(crate) async fn create_repository_label(
        &self,
        repository_id: &str,
        name: &str,
        color: &str,
    ) -> Result<String, GraphqlFailure> {
        self.execute(
            "mutation($repo: ID!, $name: String!, $color: String!) {
                createLabel(input: { repositoryId: $repo, name: $name, color: $color }) {
                    label { id }
                }
            }",
            json!({ "repo": repository_id, "name": name, "color": color }),
            "/createLabel/label/id",
        )
        .await
    }

    async fn execute<T: DeserializeOwned>(
        &self,
        query: &str,
        variables: Value,
        pointer: &str,
    ) -> Result<T, GraphqlFailure> {
        let token = self
            .tokens
            .current_access_token()
            .await
            .ok_or(GraphqlFailure::Unauthenticated)?;
        let response = self
            .client
            .post("https://api.github.com/graphql")
            .header(reqwest::header::USER_AGENT, "umbrella-core")
            .bearer_auth(&token)
            .json(&json!({ "query": query, "variables": variables }))
            .send()
            .await
            .map_err(|_| GraphqlFailure::Connection)?;

        let status = response.status();
        if status == StatusCode::TOO_MANY_REQUESTS
            || (status == StatusCode::FORBIDDEN
                && (response.headers().contains_key(reqwest::header::RETRY_AFTER)
                    || response.headers().get("x-ratelimit-remaining").is_some_and(|value| value == "0")))
        {
            return Err(GraphqlFailure::Connection);
        }
        if status == StatusCode::UNAUTHORIZED {
            return Err(GraphqlFailure::Unauthenticated);
        }
        if status == StatusCode::FORBIDDEN {
            return Err(GraphqlFailure::Forbidden);
        }
        if !status.is_success() {
            return Err(GraphqlFailure::Connection);
        }

        let body: GraphqlResponse = response.json().await.map_err(|error| {
            if error.is_decode() {
                GraphqlFailure::InvalidResponse
            } else {
                GraphqlFailure::Connection
            }
        })?;

        if !body.errors.is_empty() {
            return Err(graphql_errors(&body.errors));
        }

        let data = body.data.ok_or(GraphqlFailure::InvalidResponse)?;
        decode(data.pointer(pointer).cloned().ok_or(GraphqlFailure::InvalidResponse)?)
    }
}

fn decode<T: DeserializeOwned>(value: Value) -> Result<T, GraphqlFailure> {
    serde_json::from_value(value).map_err(|_| GraphqlFailure::InvalidResponse)
}

fn graphql_errors(errors: &[GraphqlError]) -> GraphqlFailure {
    if errors.iter().any(|error| error.kind.as_deref() == Some("RATE_LIMITED")) {
        return GraphqlFailure::Connection;
    }
    if errors.iter().any(|error| error.kind.as_deref() == Some("FORBIDDEN")) {
        return GraphqlFailure::Forbidden;
    }
    if errors.iter().all(|error| error.kind.as_deref() == Some("NOT_FOUND")) {
        return GraphqlFailure::NotFound;
    }
    GraphqlFailure::InvalidResponse
}

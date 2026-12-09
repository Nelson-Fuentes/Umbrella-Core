use std::sync::Arc;

use time::OffsetDateTime;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_json, header, method, path},
};

use super::*;
use crate::{
    authentication::{SessionQueryPort, SessionView},
    project_config::{
        SchemaCompatibilityStatus,
        domain::{
            entities::project_configuration::CURRENT_CONFIG_SCHEMA_VERSION,
            value_objects::workflow_config::{WorkflowConfig, WorkflowStatus},
        },
    },
};

const PATH: &str = "/repos/owner/specs/contents/.umbrella/config.json";

struct Session;

#[async_trait]
impl SessionQueryPort for Session {
    async fn current_session(&self) -> Option<SessionView> {
        None
    }

    async fn current_access_token(&self) -> Option<String> {
        Some("test-token".into())
    }
}

fn config(version: u32, status: &str) -> ProjectConfiguration {
    ProjectConfiguration {
        vault: None,
        schema_version: version,
        specs_repository: RepositoryRef {
            provider: "github".into(),
            owner: "owner".into(),
            name: "specs".into(),
            visibility: RepositoryVisibility::Private,
            origin: RepositoryOrigin::ExistingRemote,
        },
        vault_repository: None,
        submodules: vec![],
        workflow: WorkflowConfig::new(vec![WorkflowStatus {
            name: status.into(),
            order: 0,
            color_hex: None,
        }])
        .unwrap(),
        updated_at: OffsetDateTime::UNIX_EPOCH,
    }
}

fn content(sha: &str, config: &ProjectConfiguration) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(serde_json::json!({
        "sha": sha,
        "encoding": "base64",
        "content": STANDARD.encode(serde_json::to_vec(config).unwrap()),
    }))
}

fn adapter(server: &MockServer) -> GithubRemoteRepositoryAdapter {
    GithubRemoteRepositoryAdapter(Rest::new(server.uri().parse().unwrap(), Arc::new(Session)))
}

fn expected_write(sha: &str, config: &ProjectConfiguration) -> serde_json::Value {
    serde_json::json!({
        "message": "Update Umbrella project configuration",
        "content": STANDARD.encode(serde_json::to_vec_pretty(config).unwrap()),
        "sha": sha,
    })
}

#[tokio::test]
async fn destination_owners_include_the_account_and_only_eligible_organizations_across_pages() {
    let server = MockServer::start().await;
    let adapter = adapter(&server);
    for (after, next, nodes) in [
        (
            None,
            Some("next"),
            serde_json::json!([
                {"login": "denied", "viewerCanCreateRepositories": false},
                {"login": "allowed-first", "viewerCanCreateRepositories": true}
            ]),
        ),
        (
            Some("next"),
            None,
            serde_json::json!([
                {"login": "allowed-next", "viewerCanCreateRepositories": true}
            ]),
        ),
    ] {
        Mock::given(method("POST"))
            .and(path("/graphql"))
            .and(header("authorization", "Bearer test-token"))
            .and(move |request: &wiremock::Request| {
                let request: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
                request["variables"]["after"] == serde_json::json!(after)
                    && request["query"]
                        .as_str()
                        .unwrap()
                        .contains("viewerCanCreateRepositories")
            })
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": {"viewer": {"login": "account", "organizations": {
                    "nodes": nodes, "pageInfo": {"hasNextPage": next.is_some(), "endCursor": next}
                }}}
            })))
            .expect(1)
            .mount(&server)
            .await;
    }
    assert_eq!(
        adapter.list_destination_owners().await.unwrap(),
        ["account", "allowed-first", "allowed-next",]
    );
}

#[tokio::test]
async fn conflict_retries_with_latest_sha_and_preserves_last_writer_payload() {
    let server = MockServer::start().await;
    let adapter = adapter(&server);
    let version = CURRENT_CONFIG_SCHEMA_VERSION;
    let draft = config(version, "My edit");

    Mock::given(method("GET"))
        .and(path(PATH))
        .respond_with(content("stale", &config(version, "Original")))
        .with_priority(1)
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(PATH))
        .and(header("authorization", "Bearer test-token"))
        .and(body_json(expected_write("stale", &draft)))
        .respond_with(ResponseTemplate::new(409))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(PATH))
        .respond_with(content("fresh", &config(version, "Another client's edit")))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(PATH))
        .and(body_json(expected_write("fresh", &draft)))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;

    adapter.write_configuration(&draft).await.unwrap();
    let requests = server.received_requests().await.unwrap();
    assert_eq!(
        requests
            .iter()
            .map(|request| request.method.as_str())
            .collect::<Vec<_>>(),
        ["GET", "PUT", "GET", "PUT"]
    );
}

#[tokio::test]
async fn conflict_does_not_overwrite_a_newer_schema() {
    let server = MockServer::start().await;
    let adapter = adapter(&server);
    let version = CURRENT_CONFIG_SCHEMA_VERSION;
    let draft = config(version, "My edit");

    Mock::given(method("GET"))
        .and(path(PATH))
        .respond_with(content("stale", &config(version, "Original")))
        .with_priority(1)
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(PATH))
        .respond_with(ResponseTemplate::new(409))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(PATH))
        .respond_with(content("fresh", &config(version + 1, "Upgraded")))
        .expect(1)
        .mount(&server)
        .await;
    assert_eq!(
        adapter.write_configuration(&draft).await,
        Err(ProjectConfigError::ToolOutdated)
    );
}

#[test]
fn reads_schema_versions_and_blocks_only_the_newer_version() {
    let version = CURRENT_CONFIG_SCHEMA_VERSION;
    for (schema, status, writable) in [
        (version - 1, SchemaCompatibilityStatus::NeedsUpgrade, true),
        (version, SchemaCompatibilityStatus::UpToDate, true),
        (version + 1, SchemaCompatibilityStatus::ToolOutdated, false),
    ] {
        let config = config(schema, "Original");
        let file = Contents {
            sha: "sha".into(),
            encoding: "base64".into(),
            content: STANDARD.encode(serde_json::to_vec(&config).unwrap()),
        };
        let snapshot = file.snapshot().unwrap();
        assert_eq!(snapshot.compatibility, status);
        assert_eq!(
            snapshot.ensure_writable(),
            if writable {
                Ok(())
            } else {
                Err(ProjectConfigError::ToolOutdated)
            }
        );
        assert_eq!(snapshot.config, Some(config));
    }
    let incomplete = |version| Contents {
        sha: "sha".into(),
        encoding: "base64".into(),
        content: STANDARD
            .encode(serde_json::to_vec(&serde_json::json!({ "schema_version": version })).unwrap()),
    };
    assert_eq!(
        incomplete(version).snapshot().unwrap().compatibility,
        SchemaCompatibilityStatus::Unconfigured
    );
    assert_eq!(
        ConfigurationSnapshot::from_read(None, None).compatibility,
        SchemaCompatibilityStatus::Unconfigured
    );
    assert_eq!(
        incomplete(version + 1)
            .snapshot()
            .unwrap()
            .ensure_writable(),
        Err(ProjectConfigError::ToolOutdated)
    );
}

#[tokio::test]
async fn distinguishes_missing_oauth_scope_from_an_unavailable_repository() {
    for (scopes, expected) in [
        (
            "project, read:org",
            ProjectConfigError::RepositoryScopeRequired,
        ),
        (
            "project, repo",
            ProjectConfigError::RemoteRepositoryNotFound,
        ),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/repos/owner/specs"))
            .respond_with(ResponseTemplate::new(404).insert_header("X-OAuth-Scopes", scopes))
            .mount(&server)
            .await;

        assert_eq!(
            adapter(&server).admin_repository("owner", "specs").await,
            Err(expected)
        );
    }
}

#[tokio::test]
async fn missing_configuration_in_an_accessible_repository_is_unconfigured() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(PATH))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/owner/specs"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;

    let snapshot = adapter(&server)
        .read_configuration("owner", "specs")
        .await
        .unwrap();
    assert_eq!(
        snapshot.compatibility,
        SchemaCompatibilityStatus::Unconfigured
    );
}

#[tokio::test]
async fn empty_repository_does_not_hide_a_write_permission_error() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(PATH))
        .respond_with(ResponseTemplate::new(409))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/repos/owner/specs/branches"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(PATH))
        .respond_with(ResponseTemplate::new(404).insert_header("X-OAuth-Scopes", "project"))
        .expect(1)
        .mount(&server)
        .await;

    let draft = config(CURRENT_CONFIG_SCHEMA_VERSION, "Draft");
    assert_eq!(
        adapter(&server).write_configuration(&draft).await,
        Err(ProjectConfigError::RepositoryScopeRequired)
    );
}

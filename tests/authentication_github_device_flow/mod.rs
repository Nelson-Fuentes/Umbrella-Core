use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

use super::common;
use crate::authentication::{
    LoginPort, PollOutcomeView, SessionPort, SessionQueryPort,
    infrastructure::{
        adapters::github_identity_provider::GithubIdentityProvider,
        config::github_config::GithubConfig, datasources::github::models::DeviceCode,
        mappers::github_mapper,
    },
};

#[tokio::test]
async fn maps_poll_responses_and_applies_github_backoff() {
    let oauth = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/login/device/code"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "device_code": "internal", "user_code": "EXAMPLE",
            "verification_uri": "https://github.com/login/device", "interval": 5, "expires_in": 300
        })))
        .mount(&oauth)
        .await;
    let (service, clock) = common::service(Arc::new(
        GithubIdentityProvider::new(GithubConfig {
            client_id: "test-client".into(),
            oauth_base: oauth.uri(),
            api_base: oauth.uri(),
        })
        .unwrap(),
    ));
    let attempt = service.begin_login("github").await.unwrap();
    assert_eq!(
        attempt.verification_uri.as_deref(),
        Some("https://github.com/login/device")
    );
    for (error, advance, expected) in [("authorization_pending", 5, 5), ("slow_down", 5, 10)] {
        let _response = Mock::given(method("POST"))
            .and(path("/login/oauth/access_token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "error": error })))
            .expect(1)
            .mount_as_scoped(&oauth)
            .await;
        clock.advance(advance);
        assert_eq!(
            service.poll_login(&attempt.attempt_id).await.unwrap(),
            PollOutcomeView::Pending {
                next_poll_in_secs: expected
            }
        );
        assert_eq!(
            service.poll_login(&attempt.attempt_id).await.unwrap(),
            PollOutcomeView::Pending {
                next_poll_in_secs: expected
            }
        );
    }
    for (status, error, reason) in [
        (200, "access_denied", "denied"),
        (200, "expired_token", "expired"),
        (403, "", "provider_unavailable"),
        (503, "", "provider_unavailable"),
    ] {
        let attempt = service.begin_login("github").await.unwrap();
        let _response = Mock::given(method("POST"))
            .and(path("/login/oauth/access_token"))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({ "error": error })))
            .expect(1)
            .mount_as_scoped(&oauth)
            .await;
        clock.advance(5);
        assert!(
            matches!(service.poll_login(&attempt.attempt_id).await.unwrap(),
            PollOutcomeView::Failed { reason: actual, .. } if actual == reason)
        );
        assert!(service.sessions.load_current().unwrap().is_none());
        assert!(service.current_session().await.is_none());
        assert!(service.restore_session().await.is_none());
    }

    Mock::given(method("POST"))
        .and(path("/login/oauth/access_token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "access_token": "fixture" })),
        )
        .expect(1)
        .mount(&oauth)
        .await;
    Mock::given(method("GET"))
        .and(path("/user"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "id": 456, "login": "octocat" })),
        )
        .expect(2)
        .mount(&oauth)
        .await;
    Mock::given(method("GET"))
        .and(path("/user/emails"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(1)
        .mount(&oauth)
        .await;
    let attempt = service.begin_login("github").await.unwrap();
    clock.advance(5);
    assert!(
        matches!(service.poll_login(&attempt.attempt_id).await.unwrap(),
        PollOutcomeView::Authenticated { session } if session.user.display_name == "octocat")
    );
}

#[tokio::test]
async fn retries_transport_timeouts_during_token_exchange_and_profile_lookup() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/login/device/code"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "device_code": "internal", "user_code": "EXAMPLE",
            "verification_uri": "https://github.com/login/device", "interval": 5, "expires_in": 300
        })))
        .mount(&server)
        .await;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(250))
        .build()
        .unwrap();
    let (service, clock) = common::service(Arc::new(
        GithubIdentityProvider::with_client(
            GithubConfig {
                client_id: "test-client".into(),
                oauth_base: server.uri(),
                api_base: server.uri(),
            },
            client,
        )
        .unwrap(),
    ));
    let attempt = service.begin_login("github").await.unwrap();
    let pending = PollOutcomeView::Pending {
        next_poll_in_secs: 5,
    };
    {
        let _timeout = Mock::given(method("POST"))
            .and(path("/login/oauth/access_token"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(1)))
            .expect(1)
            .mount_as_scoped(&server)
            .await;
        clock.advance(5);
        assert_eq!(service.poll_login(&attempt.attempt_id).await.unwrap(), pending);
    }

    Mock::given(method("POST"))
        .and(path("/login/oauth/access_token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "access_token": "fixture" })),
        )
        .expect(1)
        .mount(&server)
        .await;
    {
        let _timeout = Mock::given(method("GET"))
            .and(path("/user"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(1)))
            .expect(1)
            .mount_as_scoped(&server)
            .await;
        clock.advance(5);
        assert_eq!(service.poll_login(&attempt.attempt_id).await.unwrap(), pending);
        assert!(service.current_session().await.is_none());
    }

    Mock::given(method("GET"))
        .and(path("/user"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "id": 456, "login": "octocat" })),
        )
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/user/emails"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(1)
        .mount(&server)
        .await;
    clock.advance(5);
    assert!(
        matches!(service.poll_login(&attempt.attempt_id).await.unwrap(),
            PollOutcomeView::Authenticated { session } if session.user.display_name == "octocat")
    );
}

#[tokio::test]
async fn missing_client_id_fails_before_contacting_github() {
    let (service, _) = common::service(Arc::new(
        GithubIdentityProvider::new(GithubConfig::new(String::new())).unwrap(),
    ));
    let error = service.begin_login("github").await.unwrap_err();
    assert_eq!(error.code, "missing_github_client_id");
    assert!(error.message.contains("UMBRELLA_GITHUB_CLIENT_ID"));
    assert!(service.sessions.load_current().unwrap().is_none());
    assert!(service.current_session().await.is_none());
    assert!(service.restore_session().await.is_none());
}

#[tokio::test]
async fn login_succeeds_when_optional_email_endpoint_fails() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/login/device/code"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "device_code": "internal", "user_code": "EXAMPLE",
            "verification_uri": "https://github.com/login/device", "interval": 5, "expires_in": 300
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/login/oauth/access_token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "access_token": "fixture" })),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/user"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "id": 456, "login": "octocat" })),
        )
        .mount(&server)
        .await;
    let provider = GithubIdentityProvider::new(GithubConfig {
        client_id: "test-client".into(),
        oauth_base: server.uri(),
        api_base: server.uri(),
    })
    .unwrap();
    let (service, clock) = common::service(Arc::new(provider));
    for response in [
        ResponseTemplate::new(503),
        ResponseTemplate::new(200).set_body_string("malformed JSON"),
    ] {
        let _response = Mock::given(method("GET"))
            .and(path("/user/emails"))
            .respond_with(response)
            .expect(1)
            .mount_as_scoped(&server)
            .await;
        let attempt = service.begin_login("github").await.unwrap();
        clock.advance(5);
        assert!(matches!(
            service.poll_login(&attempt.attempt_id).await.unwrap(),
            PollOutcomeView::Authenticated { session } if session.user.verified_email.is_none()
        ));
    }
}

#[test]
fn maps_the_verification_uri_from_github() {
    for uri in [
        "https://github.com/login/device",
        "https://github.com/login/device?source=fixture",
    ] {
        let challenge = github_mapper::challenge(DeviceCode {
            device_code: "internal".into(),
            user_code: "EXAMPLE".into(),
            verification_uri: uri.into(),
            expires_in: 300,
            interval: 5,
        })
        .unwrap();
        assert_eq!(challenge.challenge.verification_uri.unwrap().as_str(), uri);
    }
}

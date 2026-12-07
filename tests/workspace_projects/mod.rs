use super::{CoreConfig, MockProjects, ProviderMode, UmbrellaCore};
use crate::authentication::{PollOutcomeView, common::TestClock};
use std::sync::Arc;

mod remove_project;

#[tokio::test]
async fn projects_require_a_session_and_preserve_mock_order_and_empty_variant() {
    for (mode, empty) in [(MockProjects::Default, false), (MockProjects::Empty, true)] {
        let data = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let clock = Arc::new(TestClock::default());
        let core = UmbrellaCore::with_clock(
            CoreConfig {
                github_client_id: String::new(),
                data_dir: Some(data.clone()),
                mock_projects: mode,
                provider_mode: ProviderMode::Fake,
                fake_scenario: Default::default(),
            },
            clock.clone(),
        )
        .unwrap();
        let query = core.project_query();
        assert_eq!(
            query.remove_project("", "missing").await.unwrap_err().code,
            "unauthenticated"
        );
        assert_eq!(
            query.get_project("", "missing").await.unwrap_err().code,
            "unauthenticated"
        );
        assert_eq!(
            query.list_project_groups("").await.unwrap_err().code,
            "unauthenticated"
        );
        let challenge = core.login().begin_login("github").await.unwrap();
        clock.advance(1);
        assert!(matches!(
            core.login()
                .poll_login(&challenge.attempt_id)
                .await
                .unwrap(),
            PollOutcomeView::Authenticated { .. }
        ));
        let groups = query.list_project_groups("").await.unwrap();
        for id in ["missing", ""] {
            assert_eq!(query.get_project("", id).await.unwrap_err().code, "not_found");
        }
        assert_eq!(groups.is_empty(), empty);
        if !empty {
            let listed = &groups[0].projects[0];
            let detail = query.get_project("", &listed.id).await.unwrap();
            assert_eq!(detail.id, listed.id);
            assert_eq!(detail.description, listed.description);
            assert_eq!(detail.name, listed.name);
            assert_eq!(detail.status, listed.status);
            assert_eq!(detail.last_activity, listed.last_activity);
            assert_eq!(groups[0].projects[0].name, "Login y gestión de sesión");
            assert!(groups.iter().all(|group| {
                group
                    .projects
                    .windows(2)
                    .all(|pair| pair[0].last_activity >= pair[1].last_activity)
            }));
            assert_eq!(groups.last().unwrap().name, "Sin carpeta");
        }
        core.sessions().logout().await.unwrap();
        assert_eq!(
            query.list_project_groups("").await.unwrap_err().code,
            "unauthenticated"
        );
        std::fs::remove_dir_all(data).unwrap();
    }
}

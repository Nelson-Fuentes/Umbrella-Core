use crate::authentication::infrastructure::{
    datasources::github::models::{GithubEmail, GithubUser},
    mappers::github_mapper,
};

#[test]
fn maps_stable_subject_and_falls_back_to_login_without_verified_email() {
    let (identity, profile) = github_mapper::profile(
        GithubUser {
            id: 543,
            login: "octocat".into(),
            name: None,
            avatar_url: None,
        },
        vec![GithubEmail {
            email: "octocat@example.com".into(),
            primary: true,
            verified: false,
        }],
    )
    .unwrap();
    assert_eq!(identity.subject(), "543");
    assert_eq!(profile.display_name, "octocat");
    assert!(profile.verified_email.is_none());
}

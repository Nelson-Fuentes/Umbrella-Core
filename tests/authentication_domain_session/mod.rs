use super::{
    entities::{ProviderIdentity, Session, User},
    enums::SessionState,
    value_objects::UserProfile,
};
use crate::shared_kernel::{ProviderId, UserId};
use time::{Duration, OffsetDateTime};

#[test]
fn expired_and_closed_sessions_are_terminal() {
    let now = OffsetDateTime::UNIX_EPOCH;
    let provider = ProviderId::new("github").unwrap();
    let mut session = Session::start(UserId::generate(), provider.clone(), now, None);
    assert_eq!(session.state(), SessionState::Active);
    assert!(session.revalidate(now + Duration::seconds(60), None));
    assert!(session.expire());
    assert!(!session.revalidate(now, None));
    assert!(!session.close());
    assert_eq!(session.state(), SessionState::Expired);

    let mut session = Session::start(UserId::generate(), provider, now, None);
    assert!(session.close());
    assert!(!session.expire());
    assert!(!session.revalidate(now, None));
    assert_eq!(session.state(), SessionState::Closed);
}

#[test]
fn user_requires_unique_identities_and_a_linked_last_provider() {
    let github = ProviderId::new("github").unwrap();
    let google = ProviderId::new("google").unwrap();
    let identity = ProviderIdentity::new(github.clone(), "123").unwrap();
    let profile = UserProfile::new("Octocat", "octocat", None, None).unwrap();
    let id = UserId::generate();
    assert!(User::new(id, vec![], github.clone(), profile.clone()).is_err());
    assert!(User::new(id, vec![identity.clone()], google, profile.clone()).is_err());
    assert!(
        User::new(
            id,
            vec![identity.clone(), identity.clone()],
            github.clone(),
            profile.clone(),
        )
        .is_err()
    );
    assert!(User::new(id, vec![identity], github, profile).is_ok());
}

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering},
};

use async_trait::async_trait;
use tokio::sync::Notify;

use crate::authentication::{
    LoginPort, PollOutcomeView, SessionEventView, SessionPort, SessionQueryPort,
    domain::{
        entities::{LoginAttempt, ProviderIdentity, Session},
        enums::{LoginFailure, PollOutcome, Validity},
        errors::AuthenticationError,
        ports::{
            identity_provider_port::{IdentityProviderPort, ProviderChallenge},
            secret_store_port::SecretStorePort,
        },
        repositories::session_repository::SessionRepository,
        value_objects::{ProviderDescriptor, UserProfile},
    },
    infrastructure::{
        adapters::github_identity_provider::github_descriptor,
        fakes::{
            fake_identity_provider::FakeIdentityProvider, memory_secret_store::MemorySecretStore,
        },
    },
};

use super::common;

struct ControlledProvider {
    fake: FakeIdentityProvider,
    validation: AtomicU8,
    calls: AtomicUsize,
    denied: bool,
    fail_next_poll: AtomicBool,
    polling: Option<(Notify, Notify)>,
    validating: Option<(Notify, Notify)>,
}

impl ControlledProvider {
    fn new(denied: bool) -> Self {
        Self {
            fake: FakeIdentityProvider(github_descriptor().unwrap(), Default::default()),
            validation: AtomicU8::new(200),
            calls: AtomicUsize::new(0),
            denied,
            fail_next_poll: AtomicBool::new(false),
            polling: None,
            validating: None,
        }
    }
}

#[async_trait]
impl IdentityProviderPort for ControlledProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        self.fake.descriptor()
    }

    async fn begin(&self) -> Result<ProviderChallenge, AuthenticationError> {
        self.fake.begin().await
    }

    async fn poll(&self, attempt: &LoginAttempt) -> Result<PollOutcome, AuthenticationError> {
        if self.fail_next_poll.swap(false, Ordering::Relaxed) {
            return Err(AuthenticationError::ProviderTransport);
        }
        if let Some((started, release)) = &self.polling {
            started.notify_one();
            release.notified().await;
        }
        if self.denied {
            return Ok(PollOutcome::Failed(LoginFailure::Denied));
        }
        self.fake.poll(attempt).await
    }

    async fn fetch_profile(
        &self,
        token: &str,
    ) -> Result<(ProviderIdentity, UserProfile), AuthenticationError> {
        self.fake.fetch_profile(token).await
    }

    async fn validate(&self, _: &str) -> Result<Validity, AuthenticationError> {
        let calls = self.calls.fetch_add(1, Ordering::Relaxed);
        if let Some((started, release)) = &self.validating
            && calls != 0
        {
            started.notify_one();
            release.notified().await;
        }
        match self.validation.load(Ordering::Relaxed) {
            200 => Ok(Validity::Valid { expires_at: None }),
            1 => Ok(Validity::Invalid),
            _ => Err(AuthenticationError::ProviderUnavailable),
        }
    }
}

#[tokio::test]
async fn a_transport_failure_keeps_the_attempt_pending_until_success_or_expiration() {
    let provider = Arc::new(ControlledProvider::new(false));
    let (service, clock) = common::service(provider.clone());
    for expires in [false, true] {
        provider.fail_next_poll.store(true, Ordering::Relaxed);
        let challenge = service.begin_login("github").await.unwrap();
        clock.advance(1);
        assert_eq!(
            service.poll_login(&challenge.attempt_id).await.unwrap(),
            PollOutcomeView::Pending {
                next_poll_in_secs: 1,
            }
        );
        assert!(service.current_session().await.is_none());
        assert_eq!(
            service.poll_login(&challenge.attempt_id).await.unwrap(),
            PollOutcomeView::Pending {
                next_poll_in_secs: 1,
            }
        );
        clock.advance(if expires {
            i64::from(challenge.expires_in_secs) - 1
        } else {
            1
        });
        let outcome = service.poll_login(&challenge.attempt_id).await.unwrap();
        if expires {
            assert!(matches!(
                outcome, PollOutcomeView::Failed { reason, .. } if reason == "expired"
            ));
        } else {
            assert!(matches!(outcome, PollOutcomeView::Authenticated { .. }));
            service.logout().await.unwrap();
        }
    }
}

#[tokio::test]
async fn cancellation_while_the_provider_is_polling_prevents_session_creation() {
    let mut provider = ControlledProvider::new(false);
    provider.polling = Some((Notify::new(), Notify::new()));
    let provider = Arc::new(provider);
    let (service, clock) = common::service(provider.clone());
    let challenge = service.begin_login("github").await.unwrap();
    clock.advance(1);
    let (started, release) = provider.polling.as_ref().unwrap();
    let (outcome, ()) = tokio::join!(service.poll_login(&challenge.attempt_id), async {
        started.notified().await;
        assert_eq!(
            service.poll_login(&challenge.attempt_id).await.unwrap(),
            PollOutcomeView::Pending {
                next_poll_in_secs: 1
            }
        );
        service.cancel_login(&challenge.attempt_id).await;
        release.notify_one();
    });
    assert!(matches!(outcome.unwrap(),
        PollOutcomeView::Failed { reason, .. } if reason == "denied"));
    assert!(service.sessions.load_current().unwrap().is_none());
}

#[tokio::test]
async fn dropping_a_poll_future_allows_the_same_attempt_to_retry() {
    let mut provider = ControlledProvider::new(false);
    provider.polling = Some((Notify::new(), Notify::new()));
    let provider = Arc::new(provider);
    let (service, clock) = common::service(provider.clone());
    let challenge = service.begin_login("github").await.unwrap();
    clock.advance(1);
    let (started, release) = provider.polling.as_ref().unwrap();
    let poll = service.poll_login(&challenge.attempt_id);
    tokio::select! {
        _ = poll => panic!("provider poll should be blocked"),
        _ = started.notified() => {}
    }
    release.notify_one();
    assert!(matches!(
        service.poll_login(&challenge.attempt_id).await.unwrap(),
        PollOutcomeView::Authenticated { .. }
    ));
}

#[tokio::test]
async fn attempts_expire_at_the_advertised_deadline_and_free_registry_capacity() {
    let (service, clock) = common::service(Arc::new(ControlledProvider::new(false)));
    let first = service.begin_login("github").await.unwrap();
    for _ in 1..32 {
        service.begin_login("github").await.unwrap();
    }
    assert!(service.begin_login("github").await.is_err());
    clock.advance(first.expires_in_secs.into());
    assert!(matches!(
        service.poll_login(&first.attempt_id).await.unwrap(),
        PollOutcomeView::Failed { reason, .. } if reason == "expired"
    ));
    for _ in 0..32 {
        service.begin_login("github").await.unwrap();
    }
    assert!(service.begin_login("github").await.is_err());
}

#[tokio::test]
async fn expired_polls_in_flight_do_not_count_toward_capacity() {
    let mut provider = ControlledProvider::new(false);
    provider.polling = Some((Notify::new(), Notify::new()));
    let provider = Arc::new(provider);
    let (service, clock) = common::service(provider.clone());
    let first = service.begin_login("github").await.unwrap();
    for _ in 1..32 {
        service.begin_login("github").await.unwrap();
    }
    clock.advance(1);
    let (started, release) = provider.polling.as_ref().unwrap();
    let (outcome, ()) = tokio::join!(service.poll_login(&first.attempt_id), async {
        started.notified().await;
        clock.advance(i64::from(first.expires_in_secs) - 1);
        for _ in 0..32 {
            service.begin_login("github").await.unwrap();
        }
        release.notify_one();
    });
    assert!(matches!(
        outcome.unwrap(),
        PollOutcomeView::Failed { reason, .. } if reason == "expired"
    ));
    assert!(service.current_session().await.is_none());
}

#[tokio::test]
async fn validation_in_flight_cannot_restore_a_logged_out_session() {
    let mut provider = ControlledProvider::new(false);
    provider.validating = Some((Notify::new(), Notify::new()));
    let provider = Arc::new(provider);
    let (service, clock) = common::service(provider.clone());
    let challenge = service.begin_login("github").await.unwrap();
    clock.advance(1);
    assert!(matches!(
        service.poll_login(&challenge.attempt_id).await.unwrap(),
        PollOutcomeView::Authenticated { .. }
    ));
    let (started, release) = provider.validating.as_ref().unwrap();
    let (view, ()) = tokio::join!(service.restore_session(), async {
        started.notified().await;
        tokio::time::timeout(std::time::Duration::from_secs(1), service.logout())
            .await
            .expect("logout should not wait for provider validation")
            .unwrap();
        release.notify_one();
    });
    assert!(view.is_none());
    assert!(service.sessions.load_current().unwrap().is_none());
}

struct FailingSessionWrite(Session);

impl SessionRepository for FailingSessionWrite {
    fn load_current(&self) -> Result<Option<Session>, AuthenticationError> {
        Ok(Some(self.0.clone()))
    }

    fn save(&self, _: &Session) -> Result<(), AuthenticationError> {
        Err(AuthenticationError::Persistence)
    }

    fn delete(&self) -> Result<(), AuthenticationError> {
        panic!("the previous session must not be deleted")
    }
}

#[tokio::test]
async fn failed_replacement_keeps_previous_session_token_and_emits_no_events() {
    let (mut service, clock) = common::service(Arc::new(ControlledProvider::new(false)));
    let first = service.begin_login("github").await.unwrap();
    clock.advance(1);
    let PollOutcomeView::Authenticated { session } =
        service.poll_login(&first.attempt_id).await.unwrap()
    else {
        panic!("first login must succeed");
    };
    service.sessions = Arc::new(FailingSessionWrite(
        service.sessions.load_current().unwrap().unwrap(),
    ));
    let mut events = service.subscribe_events();
    let second = service.begin_login("github").await.unwrap();
    clock.advance(1);
    let failure = service.poll_login(&second.attempt_id).await.unwrap_err();
    assert_eq!(failure.code, "internal");
    assert_eq!(service.current_session().await, Some(session.clone()));
    assert_eq!(
        service
            .secrets
            .get(&session.session_id)
            .await
            .unwrap()
            .as_deref(),
        Some("fake-token")
    );
    assert!(matches!(
        events.0.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
}

#[derive(Default)]
struct BlockingSecretWrite {
    started: Notify,
    release: Notify,
    inner: MemorySecretStore,
}

#[async_trait]
impl SecretStorePort for BlockingSecretWrite {
    async fn put(&self, key: &str, token: &str) -> Result<(), AuthenticationError> {
        self.started.notify_one();
        self.release.notified().await;
        self.inner.put(key, token).await
    }

    async fn get(&self, key: &str) -> Result<Option<String>, AuthenticationError> {
        self.inner.get(key).await
    }

    async fn delete(&self, key: &str) -> Result<(), AuthenticationError> {
        self.inner.delete(key).await
    }
}

#[tokio::test]
async fn writing_a_secret_does_not_block_other_attempts() {
    let (mut service, clock) = common::service(Arc::new(ControlledProvider::new(false)));
    let secrets = Arc::new(BlockingSecretWrite::default());
    service.secrets = secrets.clone();
    let first = service.begin_login("github").await.unwrap();
    let second = service.begin_login("github").await.unwrap();
    clock.advance(1);
    let (outcome, ()) = tokio::join!(service.poll_login(&first.attempt_id), async {
        secrets.started.notified().await;
        tokio::time::timeout(
            std::time::Duration::from_secs(1),
            service.cancel_login(&second.attempt_id),
        )
        .await
        .expect("cancellation should not wait for secret storage");
        secrets.release.notify_one();
    });
    assert!(matches!(
        outcome.unwrap(),
        PollOutcomeView::Authenticated { .. }
    ));
    assert_eq!(
        service
            .poll_login(&second.attempt_id)
            .await
            .unwrap_err()
            .code,
        "not_found"
    );
}

#[tokio::test]
async fn restores_offline_and_detects_revocation_at_sixty_seconds() {
    let provider = Arc::new(ControlledProvider::new(false));
    let (service, clock) = common::service(provider.clone());
    let mut events = service.subscribe_events();
    let challenge = service.begin_login("github").await.unwrap();
    clock.advance(1);
    let PollOutcomeView::Authenticated { session } =
        service.poll_login(&challenge.attempt_id).await.unwrap()
    else {
        panic!("account should be accepted without organization or invitation");
    };
    assert_eq!(
        events.recv().await.unwrap(),
        SessionEventView::Started {
            session: session.clone()
        }
    );
    assert_eq!(service.restore_session().await, Some(session.clone()));
    let calls = provider.calls.load(Ordering::Relaxed);
    provider.validation.store(0, Ordering::Relaxed);
    assert_eq!(service.restore_session().await, Some(session.clone()));
    clock.advance(59);
    assert_eq!(service.current_session().await, Some(session.clone()));
    assert_eq!(provider.calls.load(Ordering::Relaxed), calls + 1);
    clock.advance(1);
    assert_eq!(service.current_session().await, Some(session.clone()));
    assert_eq!(provider.calls.load(Ordering::Relaxed), calls + 2);
    provider.validation.store(1, Ordering::Relaxed);
    assert_eq!(service.current_session().await, None);
    assert_eq!(events.recv().await.unwrap(), SessionEventView::Expired);
    assert!(
        service
            .secrets
            .get(&session.session_id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(service.sessions.load_current().unwrap().is_none());
}

#[tokio::test]
async fn restore_expels_a_revoked_session_even_before_the_refresh_interval() {
    let provider = Arc::new(ControlledProvider::new(false));
    let (service, clock) = common::service(provider.clone());
    let challenge = service.begin_login("github").await.unwrap();
    clock.advance(1);
    assert!(matches!(
        service.poll_login(&challenge.attempt_id).await.unwrap(),
        PollOutcomeView::Authenticated { .. }
    ));
    let mut events = service.subscribe_events();
    provider.validation.store(1, Ordering::Relaxed);
    assert_eq!(service.restore_session().await, None);
    assert_eq!(events.recv().await.unwrap(), SessionEventView::Expired);
}

#[tokio::test]
async fn logout_removes_session_and_secret_but_preserves_identity() {
    let (service, clock) = common::service(Arc::new(ControlledProvider::new(false)));
    let challenge = service.begin_login("github").await.unwrap();
    clock.advance(1);
    let PollOutcomeView::Authenticated { session } =
        service.poll_login(&challenge.attempt_id).await.unwrap()
    else {
        panic!("expected an authenticated session");
    };
    let mut events = service.subscribe_events();
    service.logout().await.unwrap();
    assert_eq!(events.recv().await.unwrap(), SessionEventView::Closed);
    assert!(
        service
            .secrets
            .get(&session.session_id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(service.sessions.load_current().unwrap().is_none());
    service.logout().await.unwrap();
    assert!(matches!(
        events.0.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
    let challenge = service.begin_login("github").await.unwrap();
    clock.advance(1);
    let PollOutcomeView::Authenticated { session: next } =
        service.poll_login(&challenge.attempt_id).await.unwrap()
    else {
        panic!("expected an authenticated session");
    };
    assert_eq!(next.user.id, session.user.id);
    assert_ne!(next.session_id, session.session_id);
}

struct FailedSecrets;

#[async_trait]
impl SecretStorePort for FailedSecrets {
    async fn put(&self, _: &str, _: &str) -> Result<(), AuthenticationError> {
        Err(AuthenticationError::SecureStorageUnavailable)
    }

    async fn get(&self, _: &str) -> Result<Option<String>, AuthenticationError> {
        Ok(None)
    }

    async fn delete(&self, _: &str) -> Result<(), AuthenticationError> {
        Err(AuthenticationError::SecureStorageUnavailable)
    }
}

#[tokio::test]
async fn failed_secret_deletion_does_not_prevent_logout_or_expiration() {
    for expire in [false, true] {
        let (mut service, clock) = common::service(Arc::new(ControlledProvider::new(false)));
        let challenge = service.begin_login("github").await.unwrap();
        clock.advance(1);
        assert!(matches!(
            service.poll_login(&challenge.attempt_id).await.unwrap(),
            PollOutcomeView::Authenticated { .. }
        ));
        let mut events = service.subscribe_events();
        service.secrets = Arc::new(FailedSecrets);
        assert!(
            service.current_session().await.is_some(),
            "fresh reads must not consult the secret store"
        );
        if expire {
            // A missing secret expires the session before contacting the provider.
            assert!(service.restore_session().await.is_none());
            assert_eq!(events.recv().await.unwrap(), SessionEventView::Expired);
            assert!(service.restore_session().await.is_none());
        } else {
            service.logout().await.unwrap();
            assert_eq!(events.recv().await.unwrap(), SessionEventView::Closed);
            service.logout().await.unwrap();
        }
        assert!(service.sessions.load_current().unwrap().is_none());
        assert!(matches!(
            events.0.try_recv(),
            Err(tokio::sync::broadcast::error::TryRecvError::Empty)
        ));
    }
}

#[tokio::test]
async fn denial_and_secure_storage_failure_leave_no_session() {
    for (denied, expected) in [(true, "denied"), (false, "secure_storage_unavailable")] {
        let (mut service, clock) = common::service(Arc::new(ControlledProvider::new(denied)));
        service.secrets = Arc::new(FailedSecrets);
        let challenge = service.begin_login("github").await.unwrap();
        clock.advance(1);
        assert!(
            matches!(service.poll_login(&challenge.attempt_id).await.unwrap(),
            PollOutcomeView::Failed { reason, .. } if reason == expected)
        );
        assert!(service.sessions.load_current().unwrap().is_none());
        assert!(service.restore_session().await.is_none());
    }
}

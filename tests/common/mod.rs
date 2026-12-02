use std::sync::{
    Arc,
    atomic::{AtomicI64, Ordering},
};
use time::OffsetDateTime;

use crate::{
    authentication::{
        application::{
            service::AuthenticationService, services::provider_registry::ProviderRegistry,
        },
        domain::ports::{
            identity_provider_port::IdentityProviderPort, secret_store_port::SecretStorePort,
        },
        infrastructure::{
            adapters::broadcast_event_publisher::BroadcastEventPublisher,
            fakes::{
                memory_secret_store::MemorySecretStore,
                memory_session_repository::MemorySessionRepository,
                memory_user_repository::MemoryUserRepository,
            },
        },
    },
    shared_kernel::Clock,
};

#[derive(Default)]
pub(crate) struct TestClock(AtomicI64);

impl TestClock {
    pub(crate) fn advance(&self, seconds: i64) {
        self.0.fetch_add(seconds, Ordering::Relaxed);
    }
}

impl Clock for TestClock {
    fn now(&self) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(self.0.load(Ordering::Relaxed)).unwrap()
    }
}

pub(super) fn service(
    provider: Arc<dyn IdentityProviderPort>,
) -> (AuthenticationService, Arc<TestClock>) {
    let clock = Arc::new(TestClock::default());
    (
        AuthenticationService {
            clock: clock.clone(),
            providers: ProviderRegistry::new(vec![provider]).unwrap(),
            attempts: Default::default(),
            users: Arc::new(MemoryUserRepository::default()),
            sessions: Arc::new(MemorySessionRepository::default()),
            secrets: Arc::new(MemorySecretStore::default()) as Arc<dyn SecretStorePort>,
            events: Arc::new(BroadcastEventPublisher::default()),
            session_operation: Default::default(),
        },
        clock,
    )
}

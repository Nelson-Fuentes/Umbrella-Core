use std::sync::Arc;

use super::common;
use crate::{
    authentication::{
        LoginPort, PollOutcomeView, SessionPort,
        domain::{enums::ProviderStatus, value_objects::ProviderDescriptor},
        infrastructure::fakes::fake_identity_provider::FakeIdentityProvider,
    },
    shared_kernel::ProviderId,
};

#[tokio::test]
async fn a_second_provider_can_authenticate_and_restore() {
    let provider = FakeIdentityProvider(
        ProviderDescriptor {
            id: ProviderId::new("another-provider").unwrap(),
            display_name: "Otro proveedor".into(),
            status: ProviderStatus::Enabled,
        },
        Default::default(),
    );
    let (service, clock) = common::service(Arc::new(provider));
    let attempt = service.begin_login("another-provider").await.unwrap();
    assert_eq!(
        service.poll_login(&attempt.attempt_id).await.unwrap(),
        PollOutcomeView::Pending {
            next_poll_in_secs: 1
        }
    );
    clock.advance(1);
    let PollOutcomeView::Authenticated { session } =
        service.poll_login(&attempt.attempt_id).await.unwrap()
    else {
        panic!("expected an authenticated session");
    };
    assert_eq!(session.user.provider_id, "another-provider");
    assert_eq!(service.restore_session().await, Some(session));
}

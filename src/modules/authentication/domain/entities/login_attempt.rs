use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::super::value_objects::LoginChallenge;
use crate::shared_kernel::ProviderId;

#[derive(Clone)]
pub(crate) struct LoginAttempt {
    pub(crate) id: Uuid,
    pub(crate) provider_id: ProviderId,
    pub(crate) challenge: LoginChallenge,
    pub(crate) poll_interval: u32,
    pub(crate) expires_at: OffsetDateTime,
    pub(crate) next_poll_at: OffsetDateTime,
    pub(crate) provider_reference: String,
}

impl LoginAttempt {
    pub(crate) fn new(
        provider_id: ProviderId,
        challenge: LoginChallenge,
        poll_interval: u32,
        provider_reference: String,
        now: OffsetDateTime,
    ) -> Self {
        let poll_interval = poll_interval.max(1);
        Self {
            id: Uuid::new_v4(),
            provider_id,
            expires_at: now + Duration::seconds(challenge.expires_in.into()),
            next_poll_at: now + Duration::seconds(poll_interval.into()),
            challenge,
            poll_interval,
            provider_reference,
        }
    }

    pub(crate) fn schedule_poll(&mut self, now: OffsetDateTime, slow_down: bool) {
        if slow_down {
            self.poll_interval = self.poll_interval.saturating_add(5);
        }
        self.next_poll_at = now + Duration::seconds(self.poll_interval.into());
    }
}

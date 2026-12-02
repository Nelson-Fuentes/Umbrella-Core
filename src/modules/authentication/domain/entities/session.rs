use time::OffsetDateTime;
use uuid::Uuid;

use super::super::enums::SessionState;
use crate::shared_kernel::{ProviderId, UserId};

#[derive(Clone, PartialEq)]
pub(crate) struct Session {
    id: Uuid,
    user_id: UserId,
    provider_id: ProviderId,
    created_at: OffsetDateTime,
    provider_expires_at: Option<OffsetDateTime>,
    last_validated_at: Option<OffsetDateTime>,
    state: SessionState,
}

impl Session {
    pub(crate) fn start(
        user_id: UserId,
        provider_id: ProviderId,
        now: OffsetDateTime,
        provider_expires_at: Option<OffsetDateTime>,
    ) -> Self {
        Self::rehydrate_active(
            Uuid::new_v4(),
            user_id,
            provider_id,
            now,
            provider_expires_at,
            Some(now),
        )
    }

    pub(crate) fn rehydrate_active(
        id: Uuid,
        user_id: UserId,
        provider_id: ProviderId,
        created_at: OffsetDateTime,
        provider_expires_at: Option<OffsetDateTime>,
        last_validated_at: Option<OffsetDateTime>,
    ) -> Self {
        Self {
            id,
            user_id,
            provider_id,
            created_at,
            provider_expires_at,
            last_validated_at,
            state: SessionState::Active,
        }
    }

    pub(crate) fn id(&self) -> Uuid {
        self.id
    }
    pub(crate) fn user_id(&self) -> UserId {
        self.user_id
    }
    pub(crate) fn provider_id(&self) -> &ProviderId {
        &self.provider_id
    }
    pub(crate) fn created_at(&self) -> OffsetDateTime {
        self.created_at
    }
    pub(crate) fn provider_expires_at(&self) -> Option<OffsetDateTime> {
        self.provider_expires_at
    }
    pub(crate) fn last_validated_at(&self) -> Option<OffsetDateTime> {
        self.last_validated_at
    }
    pub(crate) fn state(&self) -> SessionState {
        self.state
    }

    pub(crate) fn revalidate(
        &mut self,
        now: OffsetDateTime,
        provider_expires_at: Option<OffsetDateTime>,
    ) -> bool {
        if self.state != SessionState::Active {
            return false;
        }
        if provider_expires_at.is_some_and(|deadline| deadline <= now) {
            self.expire();
            return false;
        }
        self.last_validated_at = Some(now);
        self.provider_expires_at = provider_expires_at;
        true
    }

    pub(crate) fn expire(&mut self) -> bool {
        self.terminate(SessionState::Expired)
    }

    pub(crate) fn close(&mut self) -> bool {
        self.terminate(SessionState::Closed)
    }

    fn terminate(&mut self, state: SessionState) -> bool {
        if self.state != SessionState::Active {
            return false;
        }
        self.state = state;
        true
    }
}

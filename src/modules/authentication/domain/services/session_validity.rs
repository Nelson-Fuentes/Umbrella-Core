use time::{Duration, OffsetDateTime};

use super::super::{
    entities::Session,
    enums::{SessionState, Validity},
};

pub(crate) fn has_expired(session: &Session, now: OffsetDateTime) -> bool {
    session.state() != SessionState::Active
        || session
            .provider_expires_at()
            .is_some_and(|deadline| deadline <= now)
}

pub(crate) fn needs_validation(session: &Session, now: OffsetDateTime) -> bool {
    session
        .last_validated_at()
        .is_none_or(|last| now - last >= Duration::seconds(60))
}

pub(crate) fn apply_validity(
    session: &mut Session,
    validity: Validity,
    now: OffsetDateTime,
) -> bool {
    match validity {
        Validity::Valid { expires_at } if !has_expired(session, now) => {
            session.revalidate(now, expires_at)
        }
        _ => {
            session.expire();
            false
        }
    }
}

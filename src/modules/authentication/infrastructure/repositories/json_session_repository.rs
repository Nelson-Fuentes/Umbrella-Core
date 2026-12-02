use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use super::super::super::domain::{
    entities::Session, enums::SessionState, errors::AuthenticationError,
    repositories::session_repository::SessionRepository,
};
use super::super::datasources::json_file_datasource::JsonFileDatasource;
use crate::shared_kernel::{ProviderId, UserId};

pub(crate) struct JsonSessionRepository(pub(crate) JsonFileDatasource);

#[derive(Deserialize, Serialize)]
struct StoredSession {
    id: Uuid,
    user_id: Uuid,
    provider_id: String,
    created_at: OffsetDateTime,
    provider_expires_at: Option<OffsetDateTime>,
    last_validated_at: Option<OffsetDateTime>,
}

impl SessionRepository for JsonSessionRepository {
    fn load_current(&self) -> Result<Option<Session>, AuthenticationError> {
        let Some(value) = self.0.load::<StoredSession>()? else {
            return Ok(None);
        };
        if value.id.get_version() != Some(uuid::Version::Random)
            || value.id.get_variant() != uuid::Variant::RFC4122
        {
            return Err(AuthenticationError::Persistence);
        }
        Ok(Some(Session::rehydrate_active(
            value.id,
            UserId::new(value.user_id).map_err(|_| AuthenticationError::Persistence)?,
            ProviderId::new(value.provider_id).map_err(|_| AuthenticationError::Persistence)?,
            value.created_at,
            value.provider_expires_at,
            value.last_validated_at,
        )))
    }

    fn save(&self, session: &Session) -> Result<(), AuthenticationError> {
        if session.state() != SessionState::Active {
            return Err(AuthenticationError::Persistence);
        }
        self.0.save(&StoredSession {
            id: session.id(),
            user_id: session.user_id().as_uuid(),
            provider_id: session.provider_id().as_str().into(),
            created_at: session.created_at(),
            provider_expires_at: session.provider_expires_at(),
            last_validated_at: session.last_validated_at(),
        })
    }

    fn delete(&self) -> Result<(), AuthenticationError> {
        self.0.delete()
    }
}

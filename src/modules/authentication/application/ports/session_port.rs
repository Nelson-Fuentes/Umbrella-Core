use async_trait::async_trait;
use tokio::sync::broadcast;

use super::super::super::domain::events::session_events::SessionEvent;
use super::super::super::domain::ports::event_publisher_port::EventPublisherPort;
use super::super::dto::{CoreErrorView, SessionEventView, SessionView, mappers};

pub struct SessionEvents(pub(crate) broadcast::Receiver<SessionEvent>);

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum SessionEventsError {
    #[error("Session subscriber skipped {0} events")]
    Lagged(u64),
    #[error("Session event channel closed")]
    Closed,
}

pub(crate) trait SessionEventSource: EventPublisherPort {
    fn subscribe(&self) -> SessionEvents;
}

impl SessionEvents {
    pub async fn recv(&mut self) -> Result<SessionEventView, SessionEventsError> {
        loop {
            let event = match self.0.recv().await {
                Ok(event) => event,
                Err(broadcast::error::RecvError::Lagged(skipped)) => {
                    return Err(SessionEventsError::Lagged(skipped));
                }
                Err(broadcast::error::RecvError::Closed) => return Err(SessionEventsError::Closed),
            };
            if let Ok(view) = mappers::event_view(event) {
                return Ok(view);
            }
        }
    }
}

#[async_trait]
pub trait SessionPort: Send + Sync {
    async fn restore_session(&self) -> Option<SessionView>;
    async fn logout(&self) -> Result<(), CoreErrorView>;
    fn subscribe_events(&self) -> SessionEvents;
}

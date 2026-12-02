use super::super::events::session_events::SessionEvent;

pub(crate) trait EventPublisherPort: Send + Sync {
    fn publish(&self, event: SessionEvent);
}

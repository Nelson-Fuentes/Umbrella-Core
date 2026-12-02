use tokio::sync::broadcast;

use super::super::super::application::ports::{SessionEventSource, SessionEvents};
use super::super::super::domain::{
    events::session_events::SessionEvent, ports::event_publisher_port::EventPublisherPort,
};

pub(crate) struct BroadcastEventPublisher(broadcast::Sender<SessionEvent>);

impl Default for BroadcastEventPublisher {
    fn default() -> Self {
        Self(broadcast::channel(32).0)
    }
}

impl EventPublisherPort for BroadcastEventPublisher {
    fn publish(&self, event: SessionEvent) {
        let _ = self.0.send(event);
    }
}

impl SessionEventSource for BroadcastEventPublisher {
    fn subscribe(&self) -> SessionEvents {
        SessionEvents(self.0.subscribe())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authentication::{SessionEventView, SessionEventsError};

    #[tokio::test]
    async fn subscribers_can_resume_after_lag_and_detect_channel_closure() {
        let publisher = BroadcastEventPublisher::default();
        let mut events = publisher.subscribe();
        for _ in 0..33 {
            publisher.publish(SessionEvent::Expired);
        }
        assert_eq!(events.recv().await, Err(SessionEventsError::Lagged(1)));
        drop(publisher);
        for _ in 0..32 {
            assert_eq!(events.recv().await, Ok(SessionEventView::Expired));
        }
        assert_eq!(events.recv().await, Err(SessionEventsError::Closed));
    }
}

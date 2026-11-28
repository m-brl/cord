use std::sync::Arc;
use std::time::Duration;

use cord_gateway::{CloseAction, GatewayEvent};
use cord_model::Event;

/// What the UI is told. Emitted after the cache has applied the event.
#[derive(Debug, Clone)]
pub enum ClientEvent {
    /// Gateway handshake sent (READY or RESUMED follows as a [`ClientEvent::Dispatch`]).
    Connected,
    /// A dispatch, shared between subscribers (READY can be megabytes).
    Dispatch(Arc<Event>),
    Disconnected {
        action: CloseAction,
        code: Option<u16>,
    },
    /// The messages kept on disk are back in the cache (and searchable), after the
    /// behaviors. Follows every READY, whether or not there was anything to restore.
    MessagesRestored,
    Reconnecting {
        attempt: u32,
        delay: Duration,
    },
}

impl From<GatewayEvent> for ClientEvent {
    fn from(event: GatewayEvent) -> Self {
        match event {
            GatewayEvent::Connected => Self::Connected,
            GatewayEvent::Dispatch(event) => Self::Dispatch(Arc::new(event)),
            GatewayEvent::Disconnected { action, code } => Self::Disconnected { action, code },
            GatewayEvent::Reconnecting { attempt, delay } => Self::Reconnecting { attempt, delay },
        }
    }
}

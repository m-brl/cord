//! Moves gateway events to the disk cache (as received), through the behaviors, into the
//! cache, then to subscribers.

use std::sync::Arc;

use cord_behavior::BehaviorChain;
use cord_cache::{ApplyEvent, MessageDb};
use cord_gateway::GatewayEvent;
use tokio::sync::{broadcast, mpsc};

use crate::{CacheView, ClientEvent};

/// Runs until the gateway's event channel closes.
pub(crate) async fn run(
    mut events: mpsc::Receiver<GatewayEvent>,
    behaviors: Arc<BehaviorChain>,
    cache: CacheView,
    disk: Arc<MessageDb>,
    subscribers: broadcast::Sender<ClientEvent>,
) {
    while let Some(mut event) = events.recv().await {
        if let GatewayEvent::Dispatch(dispatch) = &mut event {
            // Before the behaviors: what they decrypt must not reach the disk in clear.
            if let Err(error) = disk.apply(dispatch) {
                tracing::warn!(%error, event = dispatch.name(), "message cache write failed");
            }
            // Before the cache lock is taken: behaviors may await.
            behaviors.on_event(dispatch).await;
        }
        let event = ClientEvent::from(event);
        if let ClientEvent::Dispatch(dispatch) = &event {
            cache.write().apply(dispatch);
        }
        // No subscriber is fine: the cache is still up to date.
        let _ = subscribers.send(event);
    }
    tracing::debug!("gateway event channel closed, event pump stopping");
}

#[cfg(test)]
mod tests {
    use cord_cache::Cache;
    use cord_model::{Event, Snowflake};

    use super::*;

    #[tokio::test]
    async fn applies_to_cache_before_broadcasting() {
        let (tx, rx) = mpsc::channel(4);
        let (out, mut sub) = broadcast::channel(4);
        let cache = CacheView::new(Cache::new());
        let disk = Arc::new(MessageDb::open_in_memory().unwrap());
        let behaviors = Arc::new(BehaviorChain::default());
        let pump = tokio::spawn(run(rx, behaviors, cache.clone(), disk, out));

        let user = serde_json::from_str(r#"{"id":"7","username":"bob"}"#).unwrap();
        tx.send(GatewayEvent::Connected).await.unwrap();
        tx.send(GatewayEvent::Dispatch(Event::UserUpdate(Box::new(user))))
            .await
            .unwrap();

        assert!(matches!(sub.recv().await.unwrap(), ClientEvent::Connected));
        let ClientEvent::Dispatch(event) = sub.recv().await.unwrap() else {
            panic!("expected a dispatch");
        };
        assert_eq!(event.name(), "USER_UPDATE");
        assert!(cache.read().users().get(Snowflake(7)).is_some());

        drop(tx);
        pump.await.unwrap();
        assert!(matches!(
            sub.recv().await,
            Err(broadcast::error::RecvError::Closed)
        ));
    }
}

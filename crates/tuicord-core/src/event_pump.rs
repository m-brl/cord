//! Moves gateway events into the cache, then to subscribers. Nothing else.

use tokio::sync::{broadcast, mpsc};
use tuicord_cache::ApplyEvent;
use tuicord_gateway::GatewayEvent;

use crate::{CacheView, ClientEvent};

/// Runs until the gateway's event channel closes.
pub(crate) async fn run(
    mut events: mpsc::Receiver<GatewayEvent>,
    cache: CacheView,
    subscribers: broadcast::Sender<ClientEvent>,
) {
    while let Some(event) = events.recv().await {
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
    use tuicord_cache::Cache;
    use tuicord_model::{Event, Snowflake};

    use super::*;

    #[tokio::test]
    async fn applies_to_cache_before_broadcasting() {
        let (tx, rx) = mpsc::channel(4);
        let (out, mut sub) = broadcast::channel(4);
        let cache = CacheView::new(Cache::new());
        let pump = tokio::spawn(run(rx, cache.clone(), out));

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

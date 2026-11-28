//! Moves gateway events to the disk cache (as received), through the behaviors, into the
//! cache, then to subscribers.

use std::sync::Arc;

use cord_behavior::BehaviorChain;
use cord_cache::{ApplyEvent, MessageDb};
use cord_gateway::GatewayEvent;
use cord_model::Event;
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
        let restore = matches!(&event, ClientEvent::Dispatch(d) if matches!(**d, Event::Ready(_)));
        let _ = subscribers.send(event);
        if restore {
            restore_messages(&disk, &behaviors, &cache).await;
            let _ = subscribers.send(ClientEvent::MessagesRestored);
        }
    }
    tracing::debug!("gateway event channel closed, event pump stopping");
}

/// Puts the messages kept on disk back into the cache (through the behaviors), so that
/// they can be searched as soon as the session starts, not only once their channel has
/// been opened.
///
/// Runs inside the pump, after READY has been broadcast: events that arrive meanwhile
/// wait their turn, so an edit or a deletion can never be undone by a stale copy. The
/// disk cache is best effort: a failure is logged.
async fn restore_messages(disk: &MessageDb, behaviors: &BehaviorChain, cache: &CacheView) {
    let mut messages = match disk.all() {
        Ok(messages) => messages,
        Err(error) => {
            tracing::warn!(%error, "cannot read the message cache");
            return;
        }
    };
    for message in &mut messages {
        behaviors.on_message(message).await;
    }
    cache.write().messages_mut().insert_many(messages);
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

    #[tokio::test]
    async fn ready_brings_the_stored_messages_back_into_the_cache() {
        let (tx, rx) = mpsc::channel(4);
        let (out, mut sub) = broadcast::channel(4);
        let cache = CacheView::new(Cache::new());
        let disk = Arc::new(MessageDb::open_in_memory().unwrap());
        let message: cord_model::Message = serde_json::from_str(
            r#"{"id":"5","channel_id":"9","author":{"id":"2","username":"bob"},
                "content":"kept on disk","timestamp":"2026-01-01T00:00:00+00:00"}"#,
        )
        .unwrap();
        disk.apply(&Event::MessageCreate(Box::new(message)))
            .unwrap();
        let behaviors = Arc::new(BehaviorChain::default());
        let pump = tokio::spawn(run(rx, behaviors, cache.clone(), disk, out));

        let ready =
            serde_json::from_str(r#"{"v":9,"user":{"id":"1","username":"me"},"session_id":"s"}"#)
                .unwrap();
        tx.send(GatewayEvent::Dispatch(Event::Ready(Box::new(ready))))
            .await
            .unwrap();
        assert!(matches!(
            sub.recv().await.unwrap(),
            ClientEvent::Dispatch(_)
        ));
        assert!(matches!(
            sub.recv().await.unwrap(),
            ClientEvent::MessagesRestored
        ));
        drop(tx);
        pump.await.unwrap();

        let cache = cache.read();
        let found = cache.messages().search("disk", None);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, Snowflake(5));
    }
}

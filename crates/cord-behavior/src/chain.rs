use std::sync::Arc;

use cord_model::{Event, Message, PartialMessage, Snowflake};

use crate::{Behavior, BehaviorError, IncomingText, OutgoingText, SendTarget};

/// The registered behaviors and the policy for running them.
///
/// Behaviors stack like middleware: outgoing text goes through them first to last,
/// incoming text last to first, so that a layer undoes what it did on the way out
/// after the layers above it.
#[derive(Debug, Default, Clone)]
pub struct BehaviorChain {
    behaviors: Vec<Arc<dyn Behavior>>,
}

impl BehaviorChain {
    pub fn new(behaviors: Vec<Arc<dyn Behavior>>) -> Self {
        Self { behaviors }
    }

    pub fn is_empty(&self) -> bool {
        self.behaviors.is_empty()
    }

    /// Transforms text before it is sent. Stops at the first error: a message that a
    /// behavior could not process (e.g. failed to encrypt) must not be sent.
    pub async fn on_send(
        &self,
        target: &SendTarget,
        content: &mut String,
    ) -> Result<(), BehaviorError> {
        for behavior in &self.behaviors {
            behavior.outgoing(OutgoingText { target, content }).await?;
        }
        Ok(())
    }

    /// Transforms a received message, and the message it replies to.
    pub async fn on_message(&self, message: &mut Message) {
        let (channel_id, message_id, author_id) =
            (message.channel_id, message.id, Some(message.author.id));
        self.incoming(channel_id, message_id, author_id, &mut message.content)
            .await;
        if let Some(referenced) = message.referenced_message.as_deref_mut() {
            let (channel_id, message_id, author_id) = (
                referenced.channel_id,
                referenced.id,
                Some(referenced.author.id),
            );
            self.incoming(channel_id, message_id, author_id, &mut referenced.content)
                .await;
        }
    }

    /// Transforms the new content of an edited message, if the update carries one.
    pub async fn on_message_update(&self, update: &mut PartialMessage) {
        let (channel_id, message_id) = (update.channel_id, update.id);
        if let Some(content) = update.content.as_mut() {
            self.incoming(channel_id, message_id, None, content).await;
        }
    }

    /// Transforms the message text carried by a gateway event; other events are untouched.
    pub async fn on_event(&self, event: &mut Event) {
        if self.is_empty() {
            return;
        }
        match event {
            Event::MessageCreate(message) => self.on_message(message).await,
            Event::MessageUpdate(update) => self.on_message_update(update).await,
            _ => {}
        }
    }

    /// Runs the incoming hooks in reverse order. A failing behavior is logged and
    /// skipped: the text stays as that behavior received it, and the rest still run.
    async fn incoming(
        &self,
        channel_id: Snowflake,
        message_id: Snowflake,
        author_id: Option<Snowflake>,
        content: &mut String,
    ) {
        for behavior in self.behaviors.iter().rev() {
            let text = IncomingText {
                channel_id,
                message_id,
                author_id,
                content,
            };
            if let Err(error) = behavior.incoming(text).await {
                tracing::warn!(%error, %channel_id, %message_id, "incoming behavior failed");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;

    use super::*;

    /// Appends its tag on the way out, removes it on the way in (fails if absent).
    #[derive(Debug)]
    struct Tag(&'static str);

    #[async_trait]
    impl Behavior for Tag {
        fn name(&self) -> &str {
            self.0
        }

        async fn outgoing(&self, text: OutgoingText<'_>) -> Result<(), BehaviorError> {
            text.content.push_str(self.0);
            Ok(())
        }

        async fn incoming(&self, text: IncomingText<'_>) -> Result<(), BehaviorError> {
            match text.content.strip_suffix(self.0) {
                Some(stripped) => {
                    *text.content = stripped.to_owned();
                    Ok(())
                }
                None => Err(BehaviorError::new(self.0, "missing tag")),
            }
        }
    }

    #[derive(Debug)]
    struct Refuse;

    #[async_trait]
    impl Behavior for Refuse {
        fn name(&self) -> &str {
            "refuse"
        }

        async fn outgoing(&self, _text: OutgoingText<'_>) -> Result<(), BehaviorError> {
            Err(BehaviorError::new("refuse", "no"))
        }
    }

    fn chain(behaviors: Vec<Arc<dyn Behavior>>) -> BehaviorChain {
        BehaviorChain::new(behaviors)
    }

    fn message(content: &str) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": "100", "channel_id": "5",
            "author": {"id": "1", "username": "alice"},
            "content": content,
            "referenced_message": {
                "id": "90", "channel_id": "5",
                "author": {"id": "2", "username": "bob"},
                "content": format!("{content}-ref")
            }
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn empty_chain_changes_nothing() {
        let chain = BehaviorChain::default();
        let mut content = "hi".to_owned();
        chain
            .on_send(&SendTarget::new(Snowflake(5)), &mut content)
            .await
            .unwrap();
        assert_eq!(content, "hi");
    }

    #[tokio::test]
    async fn outgoing_in_order_incoming_in_reverse() {
        let chain = chain(vec![Arc::new(Tag("[a]")), Arc::new(Tag("[b]"))]);
        let mut content = "hi".to_owned();
        chain
            .on_send(&SendTarget::new(Snowflake(5)), &mut content)
            .await
            .unwrap();
        assert_eq!(content, "hi[a][b]");

        // Reverse order is required: [b] must be stripped before [a].
        let mut event = Event::MessageCreate(Box::new(message("hi[a][b]")));
        chain.on_event(&mut event).await;
        let Event::MessageCreate(message) = event else {
            unreachable!()
        };
        assert_eq!(message.content, "hi");
    }

    #[tokio::test]
    async fn outgoing_error_aborts() {
        let chain = chain(vec![Arc::new(Refuse), Arc::new(Tag("[a]"))]);
        let mut content = "hi".to_owned();
        let error = chain
            .on_send(&SendTarget::new(Snowflake(5)), &mut content)
            .await
            .unwrap_err();
        assert_eq!(error.behavior, "refuse");
        assert_eq!(content, "hi", "later behaviors must not run");
    }

    #[tokio::test]
    async fn incoming_error_keeps_text_and_continues() {
        // Only [a] is present: [b] fails and is skipped, [a] still runs.
        let chain = chain(vec![Arc::new(Tag("[a]")), Arc::new(Tag("[b]"))]);
        let mut message = message("hi[a]");
        chain.on_message(&mut message).await;
        assert_eq!(message.content, "hi");
    }

    #[tokio::test]
    async fn transforms_replied_message_and_updates() {
        let chain = chain(vec![Arc::new(Tag("[a]"))]);
        let mut message = message("hi[a]");
        message.referenced_message.as_mut().unwrap().content = "ref[a]".to_owned();
        chain.on_message(&mut message).await;
        assert_eq!(message.referenced_message.unwrap().content, "ref");

        let mut update: PartialMessage = serde_json::from_value(serde_json::json!({
            "id": "100", "channel_id": "5", "content": "edited[a]"
        }))
        .unwrap();
        chain.on_message_update(&mut update).await;
        assert_eq!(update.content.as_deref(), Some("edited"));
    }
}

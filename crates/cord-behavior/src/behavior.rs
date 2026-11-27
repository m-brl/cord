use std::fmt::Debug;

use async_trait::async_trait;
use cord_model::{ChannelType, Snowflake};

use crate::BehaviorError;

/// Where a message is about to be sent, as known from the cache at send time.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SendTarget {
    pub channel_id: Snowflake,
    /// `None` when the channel is not in the cache.
    pub kind: Option<ChannelType>,
    /// The current user, once READY has been received.
    pub author_id: Option<Snowflake>,
    /// The other participants of a DM or group DM; empty for guild channels (and for
    /// channels not in the cache).
    pub recipients: Vec<Snowflake>,
}

impl SendTarget {
    pub fn new(channel_id: Snowflake) -> Self {
        Self {
            channel_id,
            ..Self::default()
        }
    }
}

/// Text about to be sent. Changing `content` changes what Discord receives.
#[derive(Debug)]
pub struct OutgoingText<'a> {
    pub target: &'a SendTarget,
    pub content: &'a mut String,
}

/// Text received (gateway event or fetched history), before anyone else sees it.
#[derive(Debug)]
pub struct IncomingText<'a> {
    pub channel_id: Snowflake,
    pub message_id: Snowflake,
    /// Absent on partial updates.
    pub author_id: Option<Snowflake>,
    pub content: &'a mut String,
}

/// A behavioral module. Both hooks default to doing nothing.
///
/// Outgoing hooks run in registration order and an error aborts the send; incoming
/// hooks run in reverse order and an error leaves the text as it was (see
/// [`crate::BehaviorChain`]).
#[async_trait]
pub trait Behavior: Send + Sync + Debug {
    /// Short identifier used in logs and errors.
    fn name(&self) -> &str;

    async fn outgoing(&self, _text: OutgoingText<'_>) -> Result<(), BehaviorError> {
        Ok(())
    }

    async fn incoming(&self, _text: IncomingText<'_>) -> Result<(), BehaviorError> {
        Ok(())
    }
}

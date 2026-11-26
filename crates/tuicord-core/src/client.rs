use std::collections::BTreeMap;

use tokio::sync::broadcast;
use tokio::task::JoinHandle;
use tuicord_gateway::payload::{GuildSubscription, GuildSubscriptionsBulk, RequestLastMessages};
use tuicord_gateway::{GatewayError, GatewayHandle};
use tuicord_http::{CreateMessage, GetMessages, HttpClient};
use tuicord_model::{Message, Snowflake};

use crate::{CacheView, ClientEvent, CoreError};

/// Member list range requested when subscribing to a channel.
const MEMBER_LIST_RANGE: [u32; 2] = [0, 99];

/// A connected Discord client. Created by [`crate::ClientBuilder::connect`].
#[derive(Debug)]
pub struct Client {
    http: HttpClient,
    gateway: GatewayHandle,
    gateway_task: JoinHandle<Result<(), GatewayError>>,
    cache: CacheView,
    /// Weak so that subscribers see the stream close once the pump stops.
    subscribers: broadcast::WeakSender<ClientEvent>,
    pump: JoinHandle<()>,
}

impl Client {
    pub(crate) fn new(
        http: HttpClient,
        gateway: GatewayHandle,
        gateway_task: JoinHandle<Result<(), GatewayError>>,
        cache: CacheView,
        subscribers: broadcast::WeakSender<ClientEvent>,
        pump: JoinHandle<()>,
    ) -> Self {
        Self {
            http,
            gateway,
            gateway_task,
            cache,
            subscribers,
            pump,
        }
    }

    /// Read access to the local state.
    pub fn cache(&self) -> &CacheView {
        &self.cache
    }

    /// A new subscription to events emitted from now on. Closed once the client stops.
    pub fn events(&self) -> broadcast::Receiver<ClientEvent> {
        match self.subscribers.upgrade() {
            Some(sender) => sender.subscribe(),
            None => broadcast::channel(1).1,
        }
    }

    /// The REST client, for endpoints without a dedicated command.
    pub fn http(&self) -> &HttpClient {
        &self.http
    }

    /// The gateway handle, for ops without a dedicated command.
    pub fn gateway(&self) -> &GatewayHandle {
        &self.gateway
    }

    /// Sends a text message. The gateway echo will update the cache again (harmlessly).
    pub async fn send_message(
        &self,
        channel_id: Snowflake,
        content: impl Into<String>,
    ) -> Result<Message, CoreError> {
        let message = self
            .http
            .create_message(channel_id, &CreateMessage::text(content))
            .await?;
        self.cache
            .write()
            .messages_mut()
            .insert_many([message.clone()]);
        Ok(message)
    }

    /// Fetches a page of history and adds it to the cache. Returns newest first, like the API.
    pub async fn fetch_messages(
        &self,
        channel_id: Snowflake,
        page: &GetMessages,
    ) -> Result<Vec<Message>, CoreError> {
        let messages = self.http.get_messages(channel_id, page).await?;
        self.cache
            .write()
            .messages_mut()
            .insert_many(messages.iter().cloned());
        Ok(messages)
    }

    /// Marks a channel as read up to `message_id`. The gateway confirms with MESSAGE_ACK.
    pub async fn ack(&self, channel_id: Snowflake, message_id: Snowflake) -> Result<(), CoreError> {
        Ok(self.http.ack_message(channel_id, message_id).await?)
    }

    /// Asks for typing, presence and thread events of a guild, plus the member list of
    /// the given channels — what the web client does when a guild is opened.
    pub async fn subscribe_guild(
        &self,
        guild_id: Snowflake,
        channel_ids: &[Snowflake],
    ) -> Result<(), CoreError> {
        let subscription = GuildSubscription {
            typing: Some(true),
            activities: Some(true),
            threads: Some(true),
            channels: channel_ids
                .iter()
                .map(|id| (*id, vec![MEMBER_LIST_RANGE]))
                .collect(),
        };
        let bulk = GuildSubscriptionsBulk {
            subscriptions: BTreeMap::from([(guild_id, subscription)]),
        };
        Ok(self.gateway.subscribe_guilds(&bulk).await?)
    }

    /// Asks the gateway for the last message of each channel (fills `last_message_id`).
    pub async fn request_last_messages(
        &self,
        guild_id: Snowflake,
        channel_ids: Vec<Snowflake>,
    ) -> Result<(), CoreError> {
        let request = RequestLastMessages {
            guild_id,
            channel_ids,
        };
        Ok(self.gateway.request_last_messages(&request).await?)
    }

    /// Closes the gateway session and waits for background tasks.
    ///
    /// Returns the gateway's fatal error if it had already stopped on one.
    pub async fn shutdown(self) -> Result<(), CoreError> {
        self.gateway.shutdown().await;
        let gateway = self
            .gateway_task
            .await
            .map_err(|e| CoreError::Task(e.to_string()))?;
        self.pump
            .await
            .map_err(|e| CoreError::Task(e.to_string()))?;
        Ok(gateway?)
    }
}

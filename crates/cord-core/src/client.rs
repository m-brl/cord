use std::collections::BTreeMap;
use std::sync::Arc;

use cord_behavior::{BehaviorChain, SendTarget};
use cord_cache::disk::RECENT_LIMIT;
use cord_cache::{ApplyEvent, MessageDb};
use cord_gateway::payload::{
    GuildSubscription, GuildSubscriptionsBulk, PresenceUpdate, RequestLastMessages,
};
use cord_gateway::{GatewayError, GatewayHandle};
use cord_http::{CreateMessage, GetMessages, HttpClient, Upload};
use cord_identity::context_properties;
use cord_model::{
    Channel, Event, Guild, Invite, InviteCode, Message, MessageReference, Snowflake, Status,
};
use cord_state::StateDb;
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

use crate::{CacheView, ClientEvent, CoreError};

/// Member list range requested when subscribing to a channel.
const MEMBER_LIST_RANGE: [u32; 2] = [0, 99];

/// Discord's default page size, when [`GetMessages::limit`] is not set.
const DEFAULT_PAGE_LIMIT: u8 = 50;

/// The Discord client only lets the latest page replace the stored messages when it
/// has more than this many messages (a smaller one tells too little about the rest).
const MIN_REPLACING_PAGE: u8 = 5;

/// How many characters a guild name has, as Discord accepts it.
const GUILD_NAME_CHARS: std::ops::RangeInclusive<usize> = 2..=100;

/// A connected Discord client. Created by [`crate::ClientBuilder::connect`].
#[derive(Debug)]
pub struct Client {
    pub(crate) http: HttpClient,
    pub(crate) gateway: GatewayHandle,
    pub(crate) gateway_task: JoinHandle<Result<(), GatewayError>>,
    pub(crate) cache: CacheView,
    pub(crate) disk: Arc<MessageDb>,
    pub(crate) state: Arc<StateDb>,
    pub(crate) behaviors: Arc<BehaviorChain>,
    /// Weak so that subscribers see the stream close once the pump stops.
    pub(crate) subscribers: broadcast::WeakSender<ClientEvent>,
    pub(crate) pump: JoinHandle<()>,
}

impl Client {
    /// The local state database (starred conversations).
    pub fn state(&self) -> &Arc<StateDb> {
        &self.state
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
    ///
    /// Raw access bypasses the behaviors: text sent or read through it is not transformed.
    pub fn http(&self) -> &HttpClient {
        &self.http
    }

    /// The gateway handle, for ops without a dedicated command (bypasses the behaviors).
    pub fn gateway(&self) -> &GatewayHandle {
        &self.gateway
    }

    /// Sends a text message through the behaviors (nothing is sent if one of them fails).
    /// The gateway echo will update the cache again (harmlessly).
    pub async fn send_message(
        &self,
        channel_id: Snowflake,
        content: impl Into<String>,
    ) -> Result<Message, CoreError> {
        self.send_message_with_files(channel_id, content, Vec::new())
            .await
    }

    /// Like [`Client::send_message`], with files. The behaviors only see the text: the
    /// files are sent as they are, and a message without text skips them altogether.
    pub async fn send_message_with_files(
        &self,
        channel_id: Snowflake,
        content: impl Into<String>,
        files: Vec<Upload>,
    ) -> Result<Message, CoreError> {
        self.send(channel_id, content.into(), files, None).await
    }

    /// Like [`Client::send_message_with_files`], as a reply to `reply_to`, a message of
    /// the same channel.
    pub async fn send_reply(
        &self,
        channel_id: Snowflake,
        reply_to: Snowflake,
        content: impl Into<String>,
        files: Vec<Upload>,
    ) -> Result<Message, CoreError> {
        self.send(channel_id, content.into(), files, Some(reply_to))
            .await
    }

    async fn send(
        &self,
        channel_id: Snowflake,
        mut content: String,
        files: Vec<Upload>,
        reply_to: Option<Snowflake>,
    ) -> Result<Message, CoreError> {
        if !content.is_empty() {
            let target = self.send_target(channel_id);
            self.behaviors.on_send(&target, &mut content).await?;
        }
        let mut body = CreateMessage::text(content);
        if let Some(message_id) = reply_to {
            body = body.reply_to(MessageReference {
                message_id: Some(message_id),
                channel_id: Some(channel_id),
                guild_id: self.guild_of(channel_id),
            });
        }
        let mut message = if files.is_empty() {
            self.http.create_message(channel_id, &body).await?
        } else {
            self.http
                .create_message_with_files(channel_id, &body, &files)
                .await?
        };
        self.behaviors.on_message(&mut message).await;
        self.cache
            .write()
            .messages_mut()
            .insert_many([message.clone()]);
        Ok(message)
    }

    /// Replaces the text of one of our messages, through the behaviors (nothing is sent if
    /// one of them fails). The gateway echo will update the cache again (harmlessly).
    pub async fn edit_message(
        &self,
        channel_id: Snowflake,
        message_id: Snowflake,
        content: impl Into<String>,
    ) -> Result<Message, CoreError> {
        let mut content = content.into();
        let target = self.send_target(channel_id);
        self.behaviors.on_send(&target, &mut content).await?;
        let mut message = self
            .http
            .edit_message(channel_id, message_id, &content)
            .await?;
        self.behaviors.on_message(&mut message).await;
        self.cache
            .write()
            .messages_mut()
            .insert_many([message.clone()]);
        Ok(message)
    }

    /// Deletes one of our messages. The cache drops it when the gateway announces it.
    pub async fn delete_message(
        &self,
        channel_id: Snowflake,
        message_id: Snowflake,
    ) -> Result<(), CoreError> {
        self.http.delete_message(channel_id, message_id).await?;
        Ok(())
    }

    /// Who a message sent to `channel_id` would reach, from the cache.
    fn send_target(&self, channel_id: Snowflake) -> SendTarget {
        let cache = self.cache.read();
        let channel = cache.channels().get(channel_id);
        let recipients = channel
            .filter(|channel| channel.kind.is_private())
            .map(|channel| channel.recipient_ids())
            .unwrap_or_default();
        SendTarget {
            channel_id,
            kind: channel.map(|channel| channel.kind),
            author_id: cache.users().current_user_id(),
            recipients,
        }
    }

    /// Opens (or finds) the DM with `user_id` and adds it to the cache, so that it can be
    /// shown right away; the gateway's own CHANNEL_CREATE, if any, only updates it.
    pub async fn open_dm(&self, user_id: Snowflake) -> Result<Channel, CoreError> {
        let channel = self.http.create_dm(&[user_id]).await?;
        self.cache
            .write()
            .apply(&Event::ChannelCreate(Box::new(channel.clone())));
        Ok(channel)
    }

    /// Joins the guild an invite leads to, the way the web client does: the invite is
    /// resolved first, then accepted with the gateway session and where it was accepted
    /// from. `invite` is a code or a link ending with one.
    ///
    /// The guild reaches the cache with the gateway's GUILD_CREATE. Discord may answer
    /// with a captcha: it goes to the [`crate::ClientBuilder::captcha_solver`], or fails
    /// with [`cord_http::HttpError::CaptchaRequired`] when there is none.
    pub async fn join_guild(&self, invite: &str) -> Result<Invite, CoreError> {
        let code = InviteCode::parse(invite)
            .ok_or_else(|| CoreError::InvalidInput(format!("not an invite: {invite}")))?;
        let resolved = self.http.get_invite(&code).await?;
        let context = context_properties::join_guild(
            resolved.guild.as_ref().map(|guild| guild.id.0),
            resolved
                .channel
                .as_ref()
                .map(|channel| (channel.id.0, channel.kind.into())),
        );
        let session_id = self.cache.read().users().session_id().map(str::to_owned);
        let mut joined = self
            .http
            .accept_invite(&code, session_id.as_deref(), Some(context))
            .await?;
        // The answer can be terser than the resolved invite.
        joined.guild = joined.guild.or(resolved.guild);
        joined.channel = joined.channel.or(resolved.channel);
        Ok(joined)
    }

    /// Creates a guild owned by the account, called `name` (trimmed). Discord gives it
    /// its default channels; it reaches the cache with the gateway's GUILD_CREATE.
    pub async fn create_guild(&self, name: &str) -> Result<Guild, CoreError> {
        let name = name.trim();
        if !GUILD_NAME_CHARS.contains(&name.chars().count()) {
            return Err(CoreError::InvalidInput(format!(
                "a server name has {} to {} characters",
                GUILD_NAME_CHARS.start(),
                GUILD_NAME_CHARS.end()
            )));
        }
        Ok(self.http.create_guild(name).await?)
    }

    /// What to call when the user opens a conversation, before fetching its history.
    ///
    /// Records the channel as recently opened, so that its recent messages are kept on
    /// disk from now on, and returns the messages kept from earlier sessions (through
    /// the behaviors, and added to the cache), newest first. They can be stale: the
    /// next [`Client::fetch_messages`] of the latest page corrects them.
    ///
    /// The disk cache is best effort: a failure is logged and gives no messages.
    pub async fn open_channel(&self, channel_id: Snowflake) -> Vec<Message> {
        let guild_id = self.guild_of(channel_id);
        let stored = self
            .disk
            .record_opened(channel_id, guild_id)
            .and_then(|()| self.disk.latest(channel_id, RECENT_LIMIT));
        let mut messages = stored.unwrap_or_else(|error| {
            tracing::warn!(%error, %channel_id, "cannot read the message cache");
            Vec::new()
        });
        for message in &mut messages {
            self.behaviors.on_message(message).await;
        }
        self.cache
            .write()
            .messages_mut()
            .insert_many(messages.iter().cloned());
        messages
    }

    /// Fetches a page of history and adds it to the cache. Returns newest first, like the API.
    ///
    /// The latest page (no `before`, `after` or `around`) replaces the cached messages it
    /// covers, on disk and in memory: those it lacks were deleted meanwhile.
    pub async fn fetch_messages(
        &self,
        channel_id: Snowflake,
        page: &GetMessages,
    ) -> Result<Vec<Message>, CoreError> {
        let mut messages = self.http.get_messages(channel_id, page).await?;
        let latest = page.before.is_none()
            && page.after.is_none()
            && page.around.is_none()
            && page.limit.unwrap_or(DEFAULT_PAGE_LIMIT) > MIN_REPLACING_PAGE;
        // As received, before the behaviors transform them.
        let guild_id = self.guild_of(channel_id);
        if let Err(error) = self
            .disk
            .store_page(guild_id, channel_id, &messages, latest)
        {
            tracing::warn!(%error, %channel_id, "cannot write the message cache");
        }
        for message in &mut messages {
            self.behaviors.on_message(message).await;
        }
        let mut cache = self.cache.write();
        if latest {
            cache
                .messages_mut()
                .replace_latest(channel_id, messages.clone());
        } else {
            cache.messages_mut().insert_many(messages.iter().cloned());
        }
        Ok(messages)
    }

    fn guild_of(&self, channel_id: Snowflake) -> Option<Snowflake> {
        self.cache
            .read()
            .channels()
            .get(channel_id)
            .and_then(|channel| channel.guild_id)
    }

    /// Marks a channel as read up to `message_id`. The gateway confirms with MESSAGE_ACK.
    pub async fn ack(&self, channel_id: Snowflake, message_id: Snowflake) -> Result<(), CoreError> {
        Ok(self.http.ack_message(channel_id, message_id).await?)
    }

    /// Says whether the account is interested in a scheduled event. The gateway confirms
    /// with GUILD_SCHEDULED_EVENT_USER_ADD / _REMOVE.
    pub async fn set_event_interest(
        &self,
        guild_id: Snowflake,
        event_id: Snowflake,
        interested: bool,
    ) -> Result<(), CoreError> {
        Ok(self
            .http
            .set_event_interest(guild_id, event_id, interested)
            .await?)
    }

    /// Learns which events of a guild the account is already interested in: the gateway
    /// only announces changes, so what was set before this session must be asked.
    ///
    /// An event that cannot be checked keeps the state we had.
    pub async fn load_event_interest(&self, guild_id: Snowflake) -> Result<(), CoreError> {
        /// How many users one request asks for.
        const PAGE: u8 = 100;
        /// Bound on the requests made for one event, whatever its audience.
        const MAX_PAGES: usize = 20;
        let (me, event_ids) = {
            let cache = self.cache.read();
            let ids: Vec<_> = cache
                .scheduled_events()
                .in_guild(guild_id)
                .iter()
                .map(|e| e.id)
                .collect();
            (cache.users().current_user_id(), ids)
        };
        let Some(me) = me else { return Ok(()) };
        'events: for event_id in event_ids {
            let mut after = None;
            let mut found = false;
            for _ in 0..MAX_PAGES {
                let page = match self
                    .http
                    .event_interested_users(guild_id, event_id, after, PAGE)
                    .await
                {
                    Ok(page) => page,
                    Err(error) => {
                        tracing::warn!(%error, %event_id, "cannot read who is interested");
                        continue 'events;
                    }
                };
                found = page.contains(&me);
                match page.iter().max() {
                    Some(last) if !found && page.len() >= usize::from(PAGE) => after = Some(*last),
                    _ => break,
                }
            }
            self.cache
                .write()
                .scheduled_events_mut()
                .set_interested(event_id, found);
        }
        Ok(())
    }

    /// Asks for typing, presence and thread events of a guild, plus the member list of
    /// the given channels — what the web client does when a guild is opened.
    pub async fn subscribe_guild(
        &self,
        guild_id: Snowflake,
        channel_ids: &[Snowflake],
    ) -> Result<(), CoreError> {
        {
            let mut cache = self.cache.write();
            for channel_id in channel_ids {
                cache.member_lists_mut().expect(guild_id, *channel_id);
            }
        }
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

    /// Sets the status of the account the way the official client does: it is saved in
    /// the user settings (so it persists and every client shows it), and the gateway is
    /// told so this session's presence changes right away.
    ///
    /// `text` is shown behind the status: `None` leaves it as it is, an empty text
    /// clears it.
    pub async fn set_status(&self, status: Status, text: Option<&str>) -> Result<(), CoreError> {
        self.http.set_status_now(status, text).await?;
        let mut update = PresenceUpdate::new(status);
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            update = update.with_custom_status(text);
        }
        Ok(self.gateway.update_presence(&update).await?)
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

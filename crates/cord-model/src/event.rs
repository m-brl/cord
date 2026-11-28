//! Typed gateway dispatch events.
//!
//! These are pure data: decoding the dispatch name into a variant is the gateway's job,
//! applying them to local state is the cache's job.

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::read_state::deserialize_read_states;
use crate::serde_util::null_as_default;
use crate::{
    Channel, Guild, GuildMemberListUpdate, Member, Message, PartialMessage, Presence,
    ReadStateEntry, ScheduledEvent, ScheduledEventUser, Snowflake, User, VoiceState,
    channel::ThreadMember,
};

/// A dispatch event received from the gateway.
#[derive(Debug, Clone)]
pub enum Event {
    Ready(Box<Ready>),
    ReadySupplemental(Box<ReadySupplemental>),
    Resumed,
    UserUpdate(Box<User>),

    GuildCreate(Box<Guild>),
    GuildUpdate(Box<Guild>),
    GuildDelete(GuildDelete),
    GuildMemberUpdate(Box<Member>),
    /// A change of the member list of the channel the client subscribed to.
    GuildMemberListUpdate(Box<GuildMemberListUpdate>),

    ChannelCreate(Box<Channel>),
    ChannelUpdate(Box<Channel>),
    ChannelDelete(Box<Channel>),
    ThreadCreate(Box<Channel>),
    ThreadUpdate(Box<Channel>),
    ThreadDelete(Box<Channel>),
    /// The current user's own membership of a thread changed (they joined it).
    ThreadMemberUpdate(Box<ThreadMember>),
    ThreadMembersUpdate(ThreadMembersUpdate),
    ThreadListSync(Box<ThreadListSync>),

    MessageCreate(Box<Message>),
    MessageUpdate(Box<PartialMessage>),
    MessageDelete(MessageDelete),
    MessageDeleteBulk(MessageDeleteBulk),
    MessageAck(MessageAck),

    TypingStart(TypingStart),
    PresenceUpdate(Box<Presence>),
    /// A user joined, left, moved between or changed their setup in a voice channel.
    VoiceStateUpdate(Box<VoiceState>),

    /// An event was announced in a guild.
    ScheduledEventCreate(Box<ScheduledEvent>),
    /// An event changed: renamed, rescheduled, started, finished, canceled…
    ScheduledEventUpdate(Box<ScheduledEvent>),
    /// An event was removed.
    ScheduledEventDelete(Box<ScheduledEvent>),
    /// Someone became interested in an event.
    ScheduledEventUserAdd(ScheduledEventUser),
    /// Someone stopped being interested in an event.
    ScheduledEventUserRemove(ScheduledEventUser),

    /// Any dispatch not modelled above, or one that failed to decode.
    Unknown {
        name: String,
        raw: Box<RawValue>,
    },
}

impl Event {
    /// The gateway dispatch name (`t`) this event corresponds to.
    pub fn name(&self) -> &str {
        match self {
            Self::Ready(_) => "READY",
            Self::ReadySupplemental(_) => "READY_SUPPLEMENTAL",
            Self::Resumed => "RESUMED",
            Self::UserUpdate(_) => "USER_UPDATE",
            Self::GuildCreate(_) => "GUILD_CREATE",
            Self::GuildUpdate(_) => "GUILD_UPDATE",
            Self::GuildDelete(_) => "GUILD_DELETE",
            Self::GuildMemberUpdate(_) => "GUILD_MEMBER_UPDATE",
            Self::GuildMemberListUpdate(_) => "GUILD_MEMBER_LIST_UPDATE",
            Self::ChannelCreate(_) => "CHANNEL_CREATE",
            Self::ChannelUpdate(_) => "CHANNEL_UPDATE",
            Self::ChannelDelete(_) => "CHANNEL_DELETE",
            Self::ThreadCreate(_) => "THREAD_CREATE",
            Self::ThreadUpdate(_) => "THREAD_UPDATE",
            Self::ThreadDelete(_) => "THREAD_DELETE",
            Self::ThreadMemberUpdate(_) => "THREAD_MEMBER_UPDATE",
            Self::ThreadMembersUpdate(_) => "THREAD_MEMBERS_UPDATE",
            Self::ThreadListSync(_) => "THREAD_LIST_SYNC",
            Self::MessageCreate(_) => "MESSAGE_CREATE",
            Self::MessageUpdate(_) => "MESSAGE_UPDATE",
            Self::MessageDelete(_) => "MESSAGE_DELETE",
            Self::MessageDeleteBulk(_) => "MESSAGE_DELETE_BULK",
            Self::MessageAck(_) => "MESSAGE_ACK",
            Self::TypingStart(_) => "TYPING_START",
            Self::PresenceUpdate(_) => "PRESENCE_UPDATE",
            Self::VoiceStateUpdate(_) => "VOICE_STATE_UPDATE",
            Self::ScheduledEventCreate(_) => "GUILD_SCHEDULED_EVENT_CREATE",
            Self::ScheduledEventUpdate(_) => "GUILD_SCHEDULED_EVENT_UPDATE",
            Self::ScheduledEventDelete(_) => "GUILD_SCHEDULED_EVENT_DELETE",
            Self::ScheduledEventUserAdd(_) => "GUILD_SCHEDULED_EVENT_USER_ADD",
            Self::ScheduledEventUserRemove(_) => "GUILD_SCHEDULED_EVENT_USER_REMOVE",
            Self::Unknown { name, .. } => name,
        }
    }
}

/// `READY` for a user account (deduplicated users, `CLIENT_STATE_V2` guilds).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ready {
    #[serde(default)]
    pub v: u8,
    pub user: User,
    pub session_id: String,
    #[serde(default)]
    pub resume_gateway_url: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub guilds: Vec<Guild>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub private_channels: Vec<Channel>,
    /// Deduplicated user objects referenced by id elsewhere in the payload.
    #[serde(default, deserialize_with = "null_as_default")]
    pub users: Vec<User>,
    /// Current user's member object per guild, parallel to `guilds`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub merged_members: Vec<Vec<Member>>,
    #[serde(default, deserialize_with = "deserialize_read_states")]
    pub read_state: Vec<ReadStateEntry>,
}

/// `READY_SUPPLEMENTAL`: presences and members that did not fit in `READY`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ReadySupplemental {
    #[serde(default)]
    pub merged_presences: MergedPresences,
    /// Members per guild, parallel to `READY.guilds`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub merged_members: Vec<Vec<Member>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct MergedPresences {
    /// Presences per guild, parallel to `READY.guilds`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub guilds: Vec<Vec<Presence>>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub friends: Vec<Presence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuildDelete {
    pub id: Snowflake,
    /// `true` for an outage; absent when the user left or was removed.
    #[serde(default, deserialize_with = "null_as_default")]
    pub unavailable: bool,
}

/// Users joined or left a thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadMembersUpdate {
    /// The thread's id.
    pub id: Snowflake,
    #[serde(default)]
    pub guild_id: Option<Snowflake>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub added_members: Vec<ThreadMember>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub removed_member_ids: Vec<Snowflake>,
}

/// The active threads of a guild (or of some of its channels) and our membership of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadListSync {
    pub guild_id: Snowflake,
    /// Parent channels the sync covers; empty means the whole guild.
    #[serde(default, deserialize_with = "null_as_default")]
    pub channel_ids: Vec<Snowflake>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub threads: Vec<Channel>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub members: Vec<ThreadMember>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageDelete {
    pub id: Snowflake,
    pub channel_id: Snowflake,
    #[serde(default)]
    pub guild_id: Option<Snowflake>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageDeleteBulk {
    pub ids: Vec<Snowflake>,
    pub channel_id: Snowflake,
    #[serde(default)]
    pub guild_id: Option<Snowflake>,
}

/// The current user read a channel up to `message_id` (possibly on another device).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageAck {
    pub channel_id: Snowflake,
    pub message_id: Snowflake,
    #[serde(default)]
    pub version: Option<u64>,
    #[serde(default)]
    pub mention_count: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypingStart {
    pub channel_id: Snowflake,
    pub user_id: Snowflake,
    #[serde(default)]
    pub guild_id: Option<Snowflake>,
    /// Unix time in seconds.
    #[serde(default)]
    pub timestamp: u64,
    #[serde(default)]
    pub member: Option<Box<Member>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_user_ready() {
        let ready: Ready = serde_json::from_str(
            r#"{
                "v":9,"user":{"id":"1","username":"me"},"session_id":"abc",
                "resume_gateway_url":"wss://gateway-us-east1-b.discord.gg",
                "guilds":[{"id":"10","properties":{"name":"G"},"channels":[]}],
                "private_channels":[{"id":"20","type":1,"recipient_ids":["2"]}],
                "users":[{"id":"2","username":"friend"}],
                "merged_members":[[{"user_id":"1","roles":[]}]],
                "read_state":{"version":1,"partial":false,"entries":[{"id":"20","last_message_id":"5"}]},
                "relationships":[],"user_settings_proto":"..."
            }"#,
        )
        .unwrap();
        assert_eq!(ready.session_id, "abc");
        assert_eq!(ready.guilds[0].name, "G");
        assert_eq!(
            ready.private_channels[0].recipient_ids(),
            vec![Snowflake(2)]
        );
        assert_eq!(ready.merged_members[0][0].user_id(), Some(Snowflake(1)));
        assert_eq!(ready.read_state.len(), 1);
    }

    #[test]
    fn unknown_event_keeps_name_and_raw() {
        let raw = RawValue::from_string(r#"{"a":1}"#.to_owned()).unwrap();
        let event = Event::Unknown {
            name: "SOMETHING_NEW".into(),
            raw,
        };
        assert_eq!(event.name(), "SOMETHING_NEW");
    }
}

use cord_model::{Event, Snowflake};

use crate::{
    ApplyEvent, ChannelStore, GuildStore, MemberListStore, MemberStore, MessageStore,
    PresenceStore, ReadStateStore, ScheduledEventStore, UserStore, VoiceStateStore,
};

/// All stores. Dispatches events to each and answers cross-store queries.
#[derive(Debug, Default)]
pub struct Cache {
    guilds: GuildStore,
    channels: ChannelStore,
    users: UserStore,
    members: MemberStore,
    member_lists: MemberListStore,
    messages: MessageStore,
    read_states: ReadStateStore,
    presences: PresenceStore,
    voice_states: VoiceStateStore,
    scheduled_events: ScheduledEventStore,
}

impl Cache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Keeps at most `capacity` messages per channel.
    pub fn with_message_capacity(capacity: usize) -> Self {
        Self {
            messages: MessageStore::with_capacity(capacity),
            ..Self::default()
        }
    }

    pub fn guilds(&self) -> &GuildStore {
        &self.guilds
    }

    pub fn channels(&self) -> &ChannelStore {
        &self.channels
    }

    pub fn users(&self) -> &UserStore {
        &self.users
    }

    pub fn members(&self) -> &MemberStore {
        &self.members
    }

    pub fn member_lists(&self) -> &MemberListStore {
        &self.member_lists
    }

    /// For noting which channel a member list was asked for.
    pub fn member_lists_mut(&mut self) -> &mut MemberListStore {
        &mut self.member_lists
    }

    pub fn messages(&self) -> &MessageStore {
        &self.messages
    }

    /// For adding history fetched over REST.
    pub fn messages_mut(&mut self) -> &mut MessageStore {
        &mut self.messages
    }

    pub fn read_states(&self) -> &ReadStateStore {
        &self.read_states
    }

    pub fn presences(&self) -> &PresenceStore {
        &self.presences
    }

    pub fn voice_states(&self) -> &VoiceStateStore {
        &self.voice_states
    }

    pub fn scheduled_events(&self) -> &ScheduledEventStore {
        &self.scheduled_events
    }

    /// For recording what REST says of our own interest in events.
    pub fn scheduled_events_mut(&mut self) -> &mut ScheduledEventStore {
        &mut self.scheduled_events
    }

    /// Whether the channel has messages newer than the user's read position.
    pub fn is_unread(&self, channel_id: Snowflake) -> bool {
        let Some(last) = self
            .channels
            .get(channel_id)
            .and_then(|c| c.last_message_id)
        else {
            return false;
        };
        self.read_states
            .last_read(channel_id)
            .is_none_or(|read| read < last)
    }

    /// Name shown for a user: guild nickname, else global name, else username.
    pub fn display_name(&self, guild_id: Option<Snowflake>, user_id: Snowflake) -> Option<&str> {
        let nick = guild_id
            .and_then(|g| self.members.get(g, user_id))
            .and_then(|m| m.nick.as_deref());
        nick.or_else(|| self.users.get(user_id).map(|u| u.display_name()))
    }
}

impl ApplyEvent for Cache {
    fn apply(&mut self, event: &Event) {
        self.guilds.apply(event);
        self.channels.apply(event);
        self.users.apply(event);
        self.members.apply(event);
        self.member_lists.apply(event);
        self.messages.apply(event);
        self.read_states.apply(event);
        self.presences.apply(event);
        self.voice_states.apply(event);
        self.scheduled_events.apply(event);
    }
}

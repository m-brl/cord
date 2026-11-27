use std::collections::{BTreeSet, HashMap};

use cord_model::event::ThreadListSync;
use cord_model::{Channel, Event, Snowflake, ThreadMember};

use crate::ApplyEvent;

/// Guild channels, threads and private channels (DMs and group DMs).
#[derive(Debug, Default)]
pub struct ChannelStore {
    channels: HashMap<Snowflake, Channel>,
    by_guild: HashMap<Snowflake, BTreeSet<Snowflake>>,
    private: BTreeSet<Snowflake>,
    /// The current user, to recognise our own entries in thread member lists.
    me: Option<Snowflake>,
}

impl ChannelStore {
    pub fn get(&self, id: Snowflake) -> Option<&Channel> {
        self.channels.get(&id)
    }

    /// Channels and threads of a guild, sorted by position then id.
    pub fn in_guild(&self, guild_id: Snowflake) -> Vec<&Channel> {
        let mut out: Vec<_> = self
            .by_guild
            .get(&guild_id)
            .into_iter()
            .flatten()
            .filter_map(|id| self.channels.get(id))
            .collect();
        out.sort_by_key(|c| (c.position.unwrap_or(i32::MAX), c.id));
        out
    }

    /// DMs and group DMs, most recently active first.
    pub fn private(&self) -> Vec<&Channel> {
        let mut out: Vec<_> = self
            .private
            .iter()
            .filter_map(|id| self.channels.get(id))
            .collect();
        out.sort_by_key(|c| std::cmp::Reverse(c.last_message_id.unwrap_or(c.id)));
        out
    }

    pub fn len(&self) -> usize {
        self.channels.len()
    }

    pub fn is_empty(&self) -> bool {
        self.channels.is_empty()
    }

    fn upsert(&mut self, channel: &Channel, guild_id: Option<Snowflake>) {
        let mut channel = channel.clone();
        channel.guild_id = channel.guild_id.or(guild_id);
        // Update payloads omit our membership; keep what we knew.
        if channel.member.is_none() {
            channel.member = self
                .channels
                .get(&channel.id)
                .and_then(|c| c.member.clone());
        }
        match channel.guild_id {
            Some(guild) => {
                self.by_guild.entry(guild).or_default().insert(channel.id);
            }
            None => {
                self.private.insert(channel.id);
            }
        }
        self.channels.insert(channel.id, channel);
    }

    fn remove(&mut self, id: Snowflake) {
        if let Some(channel) = self.channels.remove(&id) {
            match channel.guild_id {
                Some(guild) => {
                    if let Some(set) = self.by_guild.get_mut(&guild) {
                        set.remove(&id);
                    }
                }
                None => {
                    self.private.remove(&id);
                }
            }
        }
    }

    /// Marks a thread as joined or left by the current user.
    fn set_joined(&mut self, thread: Snowflake, member: Option<ThreadMember>) {
        if let Some(channel) = self.channels.get_mut(&thread) {
            channel.member = member;
        }
    }

    /// Replaces the threads under the sync's parent channels (every thread of the guild if empty).
    fn sync_threads(&mut self, sync: &ThreadListSync) {
        let stale: Vec<_> = self
            .in_guild(sync.guild_id)
            .into_iter()
            .filter(|c| {
                c.kind.is_thread()
                    && (sync.channel_ids.is_empty()
                        || c.parent_id.is_some_and(|p| sync.channel_ids.contains(&p)))
            })
            .map(|c| c.id)
            .collect();
        stale.into_iter().for_each(|id| self.remove(id));
        for thread in &sync.threads {
            self.upsert(thread, Some(sync.guild_id));
        }
        for member in &sync.members {
            if let Some(id) = member.id {
                self.set_joined(id, Some(member.clone()));
            }
        }
    }

    fn remove_guild(&mut self, guild_id: Snowflake) {
        for id in self.by_guild.remove(&guild_id).unwrap_or_default() {
            self.channels.remove(&id);
        }
    }
}

impl ApplyEvent for ChannelStore {
    fn apply(&mut self, event: &Event) {
        match event {
            Event::Ready(ready) => {
                *self = Self::default();
                self.me = Some(ready.user.id);
                for guild in &ready.guilds {
                    for c in guild.channels.iter().chain(&guild.threads) {
                        self.upsert(c, Some(guild.id));
                    }
                }
                ready
                    .private_channels
                    .iter()
                    .for_each(|c| self.upsert(c, None));
            }
            Event::GuildCreate(guild) => {
                for c in guild.channels.iter().chain(&guild.threads) {
                    self.upsert(c, Some(guild.id));
                }
            }
            Event::GuildDelete(deleted) if !deleted.unavailable => self.remove_guild(deleted.id),
            Event::ChannelCreate(c)
            | Event::ChannelUpdate(c)
            | Event::ThreadCreate(c)
            | Event::ThreadUpdate(c) => self.upsert(c, None),
            Event::ChannelDelete(c) | Event::ThreadDelete(c) => self.remove(c.id),
            Event::ThreadMemberUpdate(member) => {
                if let Some(id) = member.id {
                    self.set_joined(id, Some((**member).clone()));
                }
            }
            Event::ThreadMembersUpdate(update) => {
                if let Some(me) = self.me {
                    if let Some(own) = update.added_members.iter().find(|m| m.user_id == Some(me)) {
                        self.set_joined(update.id, Some(own.clone()));
                    }
                    if update.removed_member_ids.contains(&me) {
                        self.set_joined(update.id, None);
                    }
                }
            }
            Event::ThreadListSync(sync) => self.sync_threads(sync),
            Event::MessageCreate(m) => {
                if let Some(channel) = self.channels.get_mut(&m.channel_id) {
                    channel.last_message_id = Some(m.id);
                }
            }
            _ => {}
        }
    }
}

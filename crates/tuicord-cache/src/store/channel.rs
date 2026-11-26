use std::collections::{BTreeSet, HashMap};

use tuicord_model::{Channel, Event, Snowflake};

use crate::ApplyEvent;

/// Guild channels, threads and private channels (DMs and group DMs).
#[derive(Debug, Default)]
pub struct ChannelStore {
    channels: HashMap<Snowflake, Channel>,
    by_guild: HashMap<Snowflake, BTreeSet<Snowflake>>,
    private: BTreeSet<Snowflake>,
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
            Event::MessageCreate(m) => {
                if let Some(channel) = self.channels.get_mut(&m.channel_id) {
                    channel.last_message_id = Some(m.id);
                }
            }
            _ => {}
        }
    }
}

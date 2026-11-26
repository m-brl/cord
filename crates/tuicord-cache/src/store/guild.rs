use std::collections::HashMap;

use tuicord_model::{Event, Guild, Snowflake};

use crate::ApplyEvent;

/// Guild metadata and roles. Channels and members live in their own stores, so the
/// stored [`Guild`]s have empty `channels`, `threads` and `members`.
#[derive(Debug, Default)]
pub struct GuildStore {
    guilds: HashMap<Snowflake, Guild>,
    /// Guild order as sent in READY (the user's sidebar order is a setting, not this).
    order: Vec<Snowflake>,
}

impl GuildStore {
    pub fn get(&self, id: Snowflake) -> Option<&Guild> {
        self.guilds.get(&id)
    }

    /// Guilds in READY order, then guilds joined afterwards.
    pub fn iter(&self) -> impl Iterator<Item = &Guild> {
        self.order.iter().filter_map(|id| self.guilds.get(id))
    }

    pub fn len(&self) -> usize {
        self.guilds.len()
    }

    pub fn is_empty(&self) -> bool {
        self.guilds.is_empty()
    }

    fn upsert(&mut self, guild: &Guild) {
        let stripped = Guild {
            channels: Vec::new(),
            threads: Vec::new(),
            members: Vec::new(),
            ..guild.clone()
        };
        if self.guilds.insert(guild.id, stripped).is_none() {
            self.order.push(guild.id);
        }
    }
}

impl ApplyEvent for GuildStore {
    fn apply(&mut self, event: &Event) {
        match event {
            Event::Ready(ready) => {
                self.guilds.clear();
                self.order.clear();
                ready.guilds.iter().for_each(|g| self.upsert(g));
            }
            Event::GuildCreate(guild) => self.upsert(guild),
            Event::GuildUpdate(update) => match self.guilds.get_mut(&update.id) {
                // GUILD_UPDATE carries metadata and roles only.
                Some(guild) => {
                    guild.name.clone_from(&update.name);
                    guild.icon.clone_from(&update.icon);
                    guild.owner_id = update.owner_id;
                    guild.roles.clone_from(&update.roles);
                }
                None => self.upsert(update),
            },
            Event::GuildDelete(deleted) if deleted.unavailable => {
                if let Some(guild) = self.guilds.get_mut(&deleted.id) {
                    guild.unavailable = true;
                }
            }
            Event::GuildDelete(deleted) => {
                self.guilds.remove(&deleted.id);
                self.order.retain(|id| *id != deleted.id);
            }
            _ => {}
        }
    }
}

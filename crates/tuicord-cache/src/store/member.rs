use std::collections::HashMap;

use tuicord_model::{Event, Member, Snowflake};

use crate::ApplyEvent;

/// Guild members, keyed by `(guild, user)`.
#[derive(Debug, Default)]
pub struct MemberStore {
    members: HashMap<(Snowflake, Snowflake), Member>,
    /// READY guild order: `merged_members` arrays are parallel to it.
    ready_guilds: Vec<Snowflake>,
}

impl MemberStore {
    pub fn get(&self, guild_id: Snowflake, user_id: Snowflake) -> Option<&Member> {
        self.members.get(&(guild_id, user_id))
    }

    pub fn len(&self) -> usize {
        self.members.len()
    }

    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    fn upsert(&mut self, guild_id: Snowflake, member: &Member, fallback_user: Option<Snowflake>) {
        let Some(user_id) = member.user_id().or(fallback_user) else {
            return;
        };
        let mut member = member.clone();
        member.guild_id = Some(guild_id);
        member.user_id = Some(user_id);
        // The user object lives in the UserStore.
        member.user = None;
        self.members.insert((guild_id, user_id), member);
    }

    fn merge_parallel(&mut self, per_guild: &[Vec<Member>]) {
        let guilds = std::mem::take(&mut self.ready_guilds);
        for (guild_id, members) in guilds.iter().zip(per_guild) {
            members.iter().for_each(|m| self.upsert(*guild_id, m, None));
        }
        self.ready_guilds = guilds;
    }
}

impl ApplyEvent for MemberStore {
    fn apply(&mut self, event: &Event) {
        match event {
            Event::Ready(ready) => {
                self.members.clear();
                self.ready_guilds = ready.guilds.iter().map(|g| g.id).collect();
                for guild in &ready.guilds {
                    guild
                        .members
                        .iter()
                        .for_each(|m| self.upsert(guild.id, m, None));
                }
                self.merge_parallel(&ready.merged_members);
            }
            Event::ReadySupplemental(sup) => self.merge_parallel(&sup.merged_members),
            Event::GuildCreate(guild) => {
                guild
                    .members
                    .iter()
                    .for_each(|m| self.upsert(guild.id, m, None));
            }
            Event::GuildDelete(deleted) if !deleted.unavailable => {
                self.members.retain(|(guild, _), _| *guild != deleted.id);
            }
            Event::GuildMemberUpdate(member) => {
                if let Some(guild_id) = member.guild_id {
                    self.upsert(guild_id, member, None);
                }
            }
            Event::MessageCreate(m) => {
                if let (Some(guild_id), Some(member)) = (m.guild_id, &m.member) {
                    self.upsert(guild_id, member, Some(m.author.id));
                }
            }
            Event::TypingStart(t) => {
                if let (Some(guild_id), Some(member)) = (t.guild_id, &t.member) {
                    self.upsert(guild_id, member, Some(t.user_id));
                }
            }
            _ => {}
        }
    }
}

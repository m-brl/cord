use std::collections::HashMap;

use cord_model::{Event, Member, MemberListItem, MemberListOp, Snowflake};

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

    /// Notes the nickname of a member the list shows, whose other details are not sent.
    fn set_nick(&mut self, guild_id: Snowflake, user_id: Snowflake, nick: Option<&str>) {
        let nick = nick.filter(|nick| !nick.is_empty()).map(str::to_owned);
        match self.members.get_mut(&(guild_id, user_id)) {
            Some(member) => member.nick = nick,
            None if nick.is_some() => {
                let member = Member {
                    user: None,
                    user_id: Some(user_id),
                    guild_id: Some(guild_id),
                    nick,
                    roles: Vec::new(),
                    joined_at: None,
                };
                self.members.insert((guild_id, user_id), member);
            }
            None => {}
        }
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
                if let Some(guild_id) = m.guild_id {
                    for user in &m.mentions {
                        if let Some(member) = &user.member {
                            self.upsert(guild_id, member, Some(user.id));
                        }
                    }
                }
            }
            Event::GuildMemberListUpdate(update) => {
                for op in &update.ops {
                    let items: &[MemberListItem] = match op {
                        MemberListOp::Sync { items, .. } => items,
                        MemberListOp::Update { item, .. } | MemberListOp::Insert { item, .. } => {
                            std::slice::from_ref(item)
                        }
                        _ => &[],
                    };
                    for item in items {
                        if let MemberListItem::Member(listed) = item {
                            if let Some(user_id) = listed.user_id() {
                                self.set_nick(update.guild_id, user_id, listed.nick.as_deref());
                            }
                        }
                    }
                }
            }
            Event::TypingStart(t) => {
                if let (Some(guild_id), Some(member)) = (t.guild_id, &t.member) {
                    self.upsert(guild_id, member, Some(t.user_id));
                }
            }
            Event::VoiceStateUpdate(v) => {
                if let (Some(guild_id), Some(member)) = (v.guild_id, &v.member) {
                    self.upsert(guild_id, member, Some(v.user_id));
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const GUILD: Snowflake = Snowflake(10);

    fn nick(store: &MemberStore, user: u64) -> Option<String> {
        store.get(GUILD, Snowflake(user))?.nick.clone()
    }

    #[test]
    fn the_member_list_teaches_nicknames_and_forgets_removed_ones() {
        let mut store = MemberStore::default();
        let list = |nick: serde_json::Value| {
            let update = serde_json::from_value(json!({
                "guild_id": "10", "id": "everyone", "member_count": 1, "online_count": 1,
                "groups": [],
                "ops": [{"op": "SYNC", "range": [0, 0], "items": [
                    {"member": {"user": {"id": "2", "username": "friend"}, "nick": nick}}
                ]}],
            }))
            .unwrap();
            Event::GuildMemberListUpdate(Box::new(update))
        };
        store.apply(&list(json!("Fri")));
        assert_eq!(nick(&store, 2).as_deref(), Some("Fri"));
        store.apply(&list(json!(null)));
        assert_eq!(nick(&store, 2), None, "the nickname was removed");
    }

    #[test]
    fn mentions_teach_nicknames() {
        let mut store = MemberStore::default();
        let message = serde_json::from_value(json!({
            "id": "5", "channel_id": "11", "guild_id": "10",
            "author": {"id": "1", "username": "me"},
            "mentions": [{"id": "9", "username": "nine", "member": {"nick": "Neuf"}}],
        }))
        .unwrap();
        store.apply(&Event::MessageCreate(Box::new(message)));
        assert_eq!(nick(&store, 9).as_deref(), Some("Neuf"));
    }
}

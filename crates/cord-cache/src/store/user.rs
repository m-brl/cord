use std::collections::HashMap;

use cord_model::{Event, Snowflake, User};

use crate::ApplyEvent;

/// Every user object seen, plus who the current user is and the gateway session it is
/// connected with.
#[derive(Debug, Default)]
pub struct UserStore {
    users: HashMap<Snowflake, User>,
    me: Option<Snowflake>,
    session_id: Option<String>,
}

impl UserStore {
    pub fn get(&self, id: Snowflake) -> Option<&User> {
        self.users.get(&id)
    }

    pub fn current_user(&self) -> Option<&User> {
        self.me.and_then(|id| self.users.get(&id))
    }

    pub fn current_user_id(&self) -> Option<Snowflake> {
        self.me
    }

    /// The gateway session, from the last READY (a resumed session keeps it).
    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    pub fn len(&self) -> usize {
        self.users.len()
    }

    pub fn is_empty(&self) -> bool {
        self.users.is_empty()
    }

    fn upsert(&mut self, user: &User) {
        self.users.insert(user.id, user.clone());
    }
}

impl ApplyEvent for UserStore {
    fn apply(&mut self, event: &Event) {
        match event {
            Event::Ready(ready) => {
                self.users.clear();
                self.me = Some(ready.user.id);
                self.session_id = Some(ready.session_id.clone());
                self.upsert(&ready.user);
                ready.users.iter().for_each(|u| self.upsert(u));
                for channel in &ready.private_channels {
                    channel.recipients.iter().for_each(|u| self.upsert(u));
                }
                for member in ready.merged_members.iter().flatten() {
                    member.user.iter().for_each(|u| self.upsert(u));
                }
            }
            Event::ReadySupplemental(sup) => {
                for member in sup.merged_members.iter().flatten() {
                    member.user.iter().for_each(|u| self.upsert(u));
                }
            }
            Event::UserUpdate(user) => self.upsert(user),
            Event::GuildCreate(guild) => {
                for member in &guild.members {
                    member.user.iter().for_each(|u| self.upsert(u));
                }
            }
            Event::GuildMemberUpdate(member) => member.user.iter().for_each(|u| self.upsert(u)),
            Event::ChannelCreate(c) | Event::ChannelUpdate(c) => {
                c.recipients.iter().for_each(|u| self.upsert(u));
            }
            Event::MessageCreate(m) => {
                self.upsert(&m.author);
                m.mentions.iter().for_each(|u| self.upsert(u));
            }
            Event::TypingStart(t) => {
                if let Some(user) = t.member.as_ref().and_then(|m| m.user.as_ref()) {
                    self.upsert(user);
                }
            }
            Event::VoiceStateUpdate(v) => {
                if let Some(user) = v.member.as_ref().and_then(|m| m.user.as_ref()) {
                    self.upsert(user);
                }
            }
            _ => {}
        }
    }
}

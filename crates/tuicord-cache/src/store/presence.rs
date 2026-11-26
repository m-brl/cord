use std::collections::HashMap;

use tuicord_model::{Event, Presence, Snowflake, Status};

use crate::ApplyEvent;

/// Latest known presence per user (a user's status is the same in every guild).
#[derive(Debug, Default)]
pub struct PresenceStore {
    presences: HashMap<Snowflake, Presence>,
}

impl PresenceStore {
    pub fn get(&self, user_id: Snowflake) -> Option<&Presence> {
        self.presences.get(&user_id)
    }

    pub fn status(&self, user_id: Snowflake) -> Status {
        self.presences
            .get(&user_id)
            .map_or(Status::Offline, |p| p.status)
    }

    fn upsert(&mut self, presence: &Presence) {
        if let Some(id) = presence.user_id() {
            self.presences.insert(id, presence.clone());
        }
    }
}

impl ApplyEvent for PresenceStore {
    fn apply(&mut self, event: &Event) {
        match event {
            Event::Ready(_) => self.presences.clear(),
            Event::ReadySupplemental(sup) => {
                let merged = &sup.merged_presences;
                merged
                    .guilds
                    .iter()
                    .flatten()
                    .chain(&merged.friends)
                    .for_each(|p| self.upsert(p));
            }
            Event::PresenceUpdate(p) => self.upsert(p),
            _ => {}
        }
    }
}

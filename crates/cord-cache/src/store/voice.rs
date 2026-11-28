use std::collections::HashMap;

use cord_model::{Event, Snowflake, VoiceState};

use crate::ApplyEvent;

/// Who is connected to which voice channel, keyed by `(guild, user)`.
///
/// Only guild voice is tracked: a state without a guild (a call in a DM) is ignored.
#[derive(Debug, Default)]
pub struct VoiceStateStore {
    states: HashMap<(Snowflake, Snowflake), VoiceState>,
}

impl VoiceStateStore {
    pub fn get(&self, guild_id: Snowflake, user_id: Snowflake) -> Option<&VoiceState> {
        self.states.get(&(guild_id, user_id))
    }

    /// The users connected to `channel_id`, in a stable order (by user id).
    pub fn in_channel(&self, channel_id: Snowflake) -> Vec<&VoiceState> {
        let mut states: Vec<_> = self
            .states
            .values()
            .filter(|s| s.channel_id == Some(channel_id))
            .collect();
        states.sort_by_key(|s| s.user_id);
        states
    }

    pub fn len(&self) -> usize {
        self.states.len()
    }

    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    /// Records a state, or forgets the user when it says they are in no channel.
    fn set(&mut self, state: &VoiceState) {
        let Some(guild_id) = state.guild_id else {
            return;
        };
        let key = (guild_id, state.user_id);
        if state.channel_id.is_some() {
            self.states.insert(key, state.clone());
        } else {
            self.states.remove(&key);
        }
    }

    fn forget_guild(&mut self, guild_id: Snowflake) {
        self.states.retain(|(guild, _), _| *guild != guild_id);
    }
}

impl ApplyEvent for VoiceStateStore {
    fn apply(&mut self, event: &Event) {
        match event {
            Event::Ready(ready) => {
                self.states.clear();
                ready
                    .guilds
                    .iter()
                    .flat_map(|g| &g.voice_states)
                    .for_each(|s| self.set(s));
            }
            // A GUILD_CREATE is the whole truth about the guild, voice included.
            Event::GuildCreate(guild) => {
                self.forget_guild(guild.id);
                guild.voice_states.iter().for_each(|s| self.set(s));
            }
            Event::GuildDelete(deleted) if !deleted.unavailable => self.forget_guild(deleted.id),
            Event::VoiceStateUpdate(state) => self.set(state),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const GUILD: Snowflake = Snowflake(10);
    const LOUNGE: Snowflake = Snowflake(13);
    const STAGE: Snowflake = Snowflake(14);

    fn update(user: u64, channel: Option<u64>) -> Event {
        Event::VoiceStateUpdate(Box::new(
            serde_json::from_value(json!({
                "user_id": user.to_string(),
                "guild_id": "10",
                "channel_id": channel.map(|c| c.to_string()),
            }))
            .unwrap(),
        ))
    }

    fn guild_create(voice_states: serde_json::Value) -> Event {
        Event::GuildCreate(Box::new(
            serde_json::from_value(json!({"id": "10", "voice_states": voice_states})).unwrap(),
        ))
    }

    fn users(store: &VoiceStateStore, channel: Snowflake) -> Vec<u64> {
        store
            .in_channel(channel)
            .iter()
            .map(|s| s.user_id.0)
            .collect()
    }

    #[test]
    fn joining_listing_moving_and_leaving() {
        let mut store = VoiceStateStore::default();
        store.apply(&update(8, Some(13)));
        store.apply(&update(7, Some(13)));
        assert_eq!(users(&store, LOUNGE), [7, 8]);

        store.apply(&update(7, Some(14)));
        assert_eq!(users(&store, LOUNGE), [8]);
        assert_eq!(users(&store, STAGE), [7]);

        store.apply(&update(7, None));
        store.apply(&update(8, None));
        assert!(store.is_empty());
    }

    #[test]
    fn a_change_of_setup_replaces_the_state() {
        let mut store = VoiceStateStore::default();
        store.apply(&update(7, Some(13)));
        assert!(!store.get(GUILD, Snowflake(7)).unwrap().is_muted());

        store.apply(&Event::VoiceStateUpdate(Box::new(
            serde_json::from_value(json!({
                "user_id": "7", "guild_id": "10", "channel_id": "13", "self_mute": true
            }))
            .unwrap(),
        )));
        assert_eq!(store.len(), 1);
        assert!(store.get(GUILD, Snowflake(7)).unwrap().is_muted());
    }

    #[test]
    fn a_state_outside_a_guild_is_ignored() {
        let mut store = VoiceStateStore::default();
        store.apply(&Event::VoiceStateUpdate(Box::new(
            serde_json::from_value(json!({"user_id": "7", "channel_id": "99"})).unwrap(),
        )));
        assert!(store.is_empty());
    }

    #[test]
    fn a_guild_create_replaces_what_was_known_of_the_guild() {
        let mut store = VoiceStateStore::default();
        store.apply(&update(7, Some(13)));
        store.apply(&guild_create(json!([{"user_id": "8", "channel_id": "13"}])));
        assert_eq!(users(&store, LOUNGE), [8]);
        assert_eq!(
            store.get(GUILD, Snowflake(8)).unwrap().guild_id,
            Some(GUILD)
        );
    }

    #[test]
    fn leaving_a_guild_forgets_its_voice_but_an_outage_does_not() {
        let mut store = VoiceStateStore::default();
        store.apply(&update(7, Some(13)));

        let outage = serde_json::from_value(json!({"id": "10", "unavailable": true})).unwrap();
        store.apply(&Event::GuildDelete(outage));
        assert_eq!(store.len(), 1);

        let left = serde_json::from_value(json!({"id": "10"})).unwrap();
        store.apply(&Event::GuildDelete(left));
        assert!(store.is_empty());
    }

    #[test]
    fn ready_starts_from_scratch() {
        let mut store = VoiceStateStore::default();
        store.apply(&update(7, Some(13)));
        let ready = serde_json::from_value(json!({
            "user": {"id": "1", "username": "me"},
            "session_id": "s",
            "guilds": [{"id": "10", "voice_states": [{"user_id": "8", "channel_id": "14"}]}]
        }))
        .unwrap();
        store.apply(&Event::Ready(Box::new(ready)));
        assert_eq!(users(&store, LOUNGE), [] as [u64; 0]);
        assert_eq!(users(&store, STAGE), [8]);
    }
}

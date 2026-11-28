use std::collections::{HashMap, HashSet};

use cord_model::{Event, ScheduledEvent, ScheduledEventStatus, Snowflake};

use crate::ApplyEvent;

/// The events announced in guilds, keyed by event id.
///
/// Only what is still ahead or going on is kept: an event that is completed or canceled is
/// history, and is forgotten as soon as it says so.
#[derive(Debug, Default)]
pub struct ScheduledEventStore {
    events: HashMap<Snowflake, ScheduledEvent>,
    me: Option<Snowflake>,
    /// The events the account said it is interested in, as far as the gateway told us.
    mine: HashSet<Snowflake>,
}

impl ScheduledEventStore {
    pub fn get(&self, event_id: Snowflake) -> Option<&ScheduledEvent> {
        self.events.get(&event_id)
    }

    /// The events of a guild, soonest first (by start time, then id).
    pub fn in_guild(&self, guild_id: Snowflake) -> Vec<&ScheduledEvent> {
        let mut events: Vec<_> = self
            .events
            .values()
            .filter(|e| e.guild_id == Some(guild_id))
            .collect();
        events
            .sort_by(|a, b| (&a.scheduled_start_time, a.id).cmp(&(&b.scheduled_start_time, b.id)));
        events
    }

    /// The events going on now in a guild.
    pub fn live_in_guild(&self, guild_id: Snowflake) -> Vec<&ScheduledEvent> {
        let mut events = self.in_guild(guild_id);
        events.retain(|e| e.status == ScheduledEventStatus::Active);
        events
    }

    /// Whether the account is interested in the event.
    pub fn is_interested(&self, event_id: Snowflake) -> bool {
        self.mine.contains(&event_id)
    }

    /// Records what we learned over REST about our own interest in an event we know of.
    /// Only the gateway tells us when it changes, so this is how a session starts knowing.
    pub fn set_interested(&mut self, event_id: Snowflake, interested: bool) {
        if !self.events.contains_key(&event_id) {
            return;
        }
        if interested {
            self.mine.insert(event_id);
        } else {
            self.mine.remove(&event_id);
        }
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Records an event, or forgets it when it is over.
    ///
    /// An update that does not say how many are interested keeps the count we had.
    fn set(&mut self, event: &ScheduledEvent) {
        if event.guild_id.is_none() {
            return;
        }
        if matches!(
            event.status,
            ScheduledEventStatus::Completed | ScheduledEventStatus::Canceled
        ) {
            self.events.remove(&event.id);
            self.mine.remove(&event.id);
            return;
        }
        let mut event = event.clone();
        if event.user_count.is_none() {
            event.user_count = self.events.get(&event.id).and_then(|e| e.user_count);
        }
        self.events.insert(event.id, event);
    }

    fn forget_guild(&mut self, guild_id: Snowflake) {
        self.events.retain(|_, e| e.guild_id != Some(guild_id));
        let events = &self.events;
        self.mine.retain(|id| events.contains_key(id));
    }

    /// One more (or less) user interested in an event we know of.
    fn interested(&mut self, event_id: Snowflake, more: bool) {
        if let Some(event) = self.events.get_mut(&event_id) {
            let count = event.user_count.unwrap_or(0);
            event.user_count = Some(if more {
                count.saturating_add(1)
            } else {
                count.saturating_sub(1)
            });
        }
    }
}

impl ApplyEvent for ScheduledEventStore {
    fn apply(&mut self, event: &Event) {
        match event {
            Event::Ready(ready) => {
                self.events.clear();
                self.mine.clear();
                self.me = Some(ready.user.id);
                ready
                    .guilds
                    .iter()
                    .flat_map(|g| &g.scheduled_events)
                    .for_each(|e| self.set(e));
            }
            // A GUILD_CREATE is the whole truth about the guild, its events included.
            Event::GuildCreate(guild) => {
                self.forget_guild(guild.id);
                guild.scheduled_events.iter().for_each(|e| self.set(e));
            }
            Event::GuildDelete(deleted) if !deleted.unavailable => self.forget_guild(deleted.id),
            Event::ScheduledEventCreate(e) | Event::ScheduledEventUpdate(e) => self.set(e),
            Event::ScheduledEventDelete(e) => {
                self.events.remove(&e.id);
                self.mine.remove(&e.id);
            }
            Event::ScheduledEventUserAdd(who) => {
                self.interested(who.guild_scheduled_event_id, true);
                if Some(who.user_id) == self.me {
                    self.mine.insert(who.guild_scheduled_event_id);
                }
            }
            Event::ScheduledEventUserRemove(who) => {
                self.interested(who.guild_scheduled_event_id, false);
                if Some(who.user_id) == self.me {
                    self.mine.remove(&who.guild_scheduled_event_id);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const GUILD: Snowflake = Snowflake(10);

    fn payload(id: u64, start: &str, status: u8) -> Value {
        json!({
            "id": id.to_string(),
            "guild_id": "10",
            "name": format!("event {id}"),
            "scheduled_start_time": start,
            "status": status,
            "entity_type": 2,
            "user_count": 3,
        })
    }

    fn scheduled(id: u64, start: &str, status: u8) -> ScheduledEvent {
        serde_json::from_value(payload(id, start, status)).unwrap()
    }

    fn create(id: u64, start: &str) -> Event {
        Event::ScheduledEventCreate(Box::new(scheduled(id, start, 1)))
    }

    fn update(value: Value) -> Event {
        Event::ScheduledEventUpdate(Box::new(serde_json::from_value(value).unwrap()))
    }

    fn user(event: u64, add: bool) -> Event {
        let who = serde_json::from_value(json!({
            "guild_scheduled_event_id": event.to_string(),
            "user_id": "7",
            "guild_id": "10",
        }))
        .unwrap();
        if add {
            Event::ScheduledEventUserAdd(who)
        } else {
            Event::ScheduledEventUserRemove(who)
        }
    }

    fn guild_create(events: Value) -> Event {
        Event::GuildCreate(Box::new(
            serde_json::from_value(json!({"id": "10", "guild_scheduled_events": events})).unwrap(),
        ))
    }

    fn ids(store: &ScheduledEventStore) -> Vec<u64> {
        store.in_guild(GUILD).iter().map(|e| e.id.0).collect()
    }

    #[test]
    fn interest_learned_over_rest_is_kept_and_only_for_known_events() {
        let mut store = ScheduledEventStore::default();
        store.apply(&create(1, "2026-12-03T20:00:00+00:00"));
        store.set_interested(Snowflake(1), true);
        assert!(store.is_interested(Snowflake(1)));
        store.set_interested(Snowflake(1), false);
        assert!(!store.is_interested(Snowflake(1)));
        store.set_interested(Snowflake(9), true);
        assert!(!store.is_interested(Snowflake(9)));
    }

    #[test]
    fn only_my_own_interest_is_remembered() {
        let mut store = ScheduledEventStore::default();
        store.apply(&create(1, "2026-12-03T20:00:00+00:00"));
        // Someone else (user 7) is interested; we are not them.
        store.apply(&user(1, true));
        assert!(!store.is_interested(Snowflake(1)));
        assert_eq!(store.get(Snowflake(1)).unwrap().user_count, Some(4));

        store.me = Some(Snowflake(7));
        store.apply(&user(1, true));
        assert!(store.is_interested(Snowflake(1)));
        store.apply(&user(1, false));
        assert!(!store.is_interested(Snowflake(1)));
    }

    #[test]
    fn my_interest_goes_with_the_event() {
        let mut store = ScheduledEventStore {
            me: Some(Snowflake(7)),
            ..Default::default()
        };
        store.apply(&create(1, "2026-12-03T20:00:00+00:00"));
        store.apply(&user(1, true));
        store.apply(&update(payload(1, "2026-12-03T20:00:00+00:00", 4)));
        assert!(!store.is_interested(Snowflake(1)));
    }

    #[test]
    fn events_are_listed_soonest_first() {
        let mut store = ScheduledEventStore::default();
        store.apply(&create(2, "2026-12-03T20:00:00+00:00"));
        store.apply(&create(1, "2026-12-05T20:00:00+00:00"));
        store.apply(&create(3, "2026-12-03T20:00:00+00:00"));
        assert_eq!(ids(&store), [2, 3, 1]);
    }

    #[test]
    fn an_event_belongs_to_its_guild_only() {
        let mut store = ScheduledEventStore::default();
        store.apply(&create(1, "2026-12-03T20:00:00+00:00"));
        assert!(store.in_guild(Snowflake(99)).is_empty());
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn an_event_without_a_guild_is_ignored() {
        let mut store = ScheduledEventStore::default();
        let mut value = payload(1, "2026-12-03T20:00:00+00:00", 1);
        value.as_object_mut().unwrap().remove("guild_id");
        store.apply(&update(value));
        assert!(store.is_empty());
    }

    #[test]
    fn an_update_replaces_the_event() {
        let mut store = ScheduledEventStore::default();
        store.apply(&create(1, "2026-12-03T20:00:00+00:00"));
        let mut value = payload(1, "2026-12-09T20:00:00+00:00", 2);
        value["name"] = json!("renamed");
        store.apply(&update(value));
        let event = store.get(Snowflake(1)).unwrap();
        assert_eq!(event.name, "renamed");
        assert_eq!(event.scheduled_start_time, "2026-12-09T20:00:00+00:00");
        assert_eq!(store.live_in_guild(GUILD).len(), 1);
    }

    #[test]
    fn an_update_without_a_count_keeps_the_one_we_had() {
        let mut store = ScheduledEventStore::default();
        store.apply(&create(1, "2026-12-03T20:00:00+00:00"));
        let mut value = payload(1, "2026-12-03T20:00:00+00:00", 1);
        value.as_object_mut().unwrap().remove("user_count");
        store.apply(&update(value));
        assert_eq!(store.get(Snowflake(1)).unwrap().user_count, Some(3));
    }

    #[test]
    fn a_finished_or_canceled_event_is_forgotten() {
        let mut store = ScheduledEventStore::default();
        store.apply(&create(1, "2026-12-03T20:00:00+00:00"));
        store.apply(&create(2, "2026-12-04T20:00:00+00:00"));
        store.apply(&update(payload(1, "2026-12-03T20:00:00+00:00", 3)));
        store.apply(&update(payload(2, "2026-12-04T20:00:00+00:00", 4)));
        assert!(store.is_empty());
    }

    #[test]
    fn an_unknown_status_is_kept() {
        let mut store = ScheduledEventStore::default();
        store.apply(&update(payload(1, "2026-12-03T20:00:00+00:00", 9)));
        assert_eq!(ids(&store), [1]);
    }

    #[test]
    fn deleting_an_event() {
        let mut store = ScheduledEventStore::default();
        store.apply(&create(1, "2026-12-03T20:00:00+00:00"));
        store.apply(&Event::ScheduledEventDelete(Box::new(scheduled(
            1,
            "2026-12-03T20:00:00+00:00",
            1,
        ))));
        assert!(store.is_empty());
    }

    #[test]
    fn interested_users_are_counted() {
        let mut store = ScheduledEventStore::default();
        store.apply(&create(1, "2026-12-03T20:00:00+00:00"));
        store.apply(&user(1, true));
        store.apply(&user(1, true));
        assert_eq!(store.get(Snowflake(1)).unwrap().user_count, Some(5));
        store.apply(&user(1, false));
        assert_eq!(store.get(Snowflake(1)).unwrap().user_count, Some(4));
        // An event we do not know of is not made up.
        store.apply(&user(99, true));
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn the_count_never_goes_below_zero() {
        let mut store = ScheduledEventStore::default();
        let mut value = payload(1, "2026-12-03T20:00:00+00:00", 1);
        value["user_count"] = json!(0);
        store.apply(&update(value));
        store.apply(&user(1, false));
        assert_eq!(store.get(Snowflake(1)).unwrap().user_count, Some(0));
    }

    #[test]
    fn a_guild_create_is_the_whole_truth() {
        let mut store = ScheduledEventStore::default();
        store.apply(&create(1, "2026-12-03T20:00:00+00:00"));
        store.apply(&guild_create(json!([
            {"id": "2", "name": "b", "scheduled_start_time": "2026-12-04T20:00:00+00:00",
             "status": 1},
        ])));
        assert_eq!(ids(&store), [2], "the stale event is gone");
        // The guild filled in the id the payload did not carry.
        assert_eq!(store.get(Snowflake(2)).unwrap().guild_id, Some(GUILD));
    }

    #[test]
    fn leaving_a_guild_forgets_its_events_but_an_outage_does_not() {
        let mut store = ScheduledEventStore::default();
        store.apply(&create(1, "2026-12-03T20:00:00+00:00"));
        let outage = Event::GuildDelete(
            serde_json::from_value(json!({"id": "10", "unavailable": true})).unwrap(),
        );
        store.apply(&outage);
        assert_eq!(ids(&store), [1]);
        let left = Event::GuildDelete(serde_json::from_value(json!({"id": "10"})).unwrap());
        store.apply(&left);
        assert!(store.is_empty());
    }
}

use serde::{Deserialize, Serialize};

use crate::serde_util::null_as_default;
use crate::{Snowflake, User};

/// Where a scheduled event lives. Unknown values are preserved rather than rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
pub enum ScheduledEventKind {
    /// On a stage channel.
    Stage,
    /// In a voice channel.
    Voice,
    /// Somewhere else: `entity_metadata.location` says where.
    External,
    Unknown(u8),
}

impl Default for ScheduledEventKind {
    fn default() -> Self {
        Self::Unknown(0)
    }
}

impl From<u8> for ScheduledEventKind {
    fn from(v: u8) -> Self {
        match v {
            1 => Self::Stage,
            2 => Self::Voice,
            3 => Self::External,
            other => Self::Unknown(other),
        }
    }
}

impl From<ScheduledEventKind> for u8 {
    fn from(v: ScheduledEventKind) -> Self {
        match v {
            ScheduledEventKind::Stage => 1,
            ScheduledEventKind::Voice => 2,
            ScheduledEventKind::External => 3,
            ScheduledEventKind::Unknown(other) => other,
        }
    }
}

/// Where a scheduled event is in its life. Unknown values are preserved rather than rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
pub enum ScheduledEventStatus {
    /// Announced, not started yet.
    Scheduled,
    /// Going on now.
    Active,
    Completed,
    Canceled,
    Unknown(u8),
}

impl Default for ScheduledEventStatus {
    fn default() -> Self {
        Self::Unknown(0)
    }
}

impl From<u8> for ScheduledEventStatus {
    fn from(v: u8) -> Self {
        match v {
            1 => Self::Scheduled,
            2 => Self::Active,
            3 => Self::Completed,
            4 => Self::Canceled,
            other => Self::Unknown(other),
        }
    }
}

impl From<ScheduledEventStatus> for u8 {
    fn from(v: ScheduledEventStatus) -> Self {
        match v {
            ScheduledEventStatus::Scheduled => 1,
            ScheduledEventStatus::Active => 2,
            ScheduledEventStatus::Completed => 3,
            ScheduledEventStatus::Canceled => 4,
            ScheduledEventStatus::Unknown(other) => other,
        }
    }
}

impl ScheduledEventStatus {
    /// Still worth showing: announced or going on. A finished or canceled event is history.
    pub fn is_upcoming_or_live(self) -> bool {
        matches!(self, Self::Scheduled | Self::Active)
    }
}

/// Extra data of an event; only an [`ScheduledEventKind::External`] one has a location.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ScheduledEventMetadata {
    #[serde(default)]
    pub location: Option<String>,
}

/// An event announced in a guild (`GUILD_SCHEDULED_EVENT_*`).
///
/// The events of a `GUILD_CREATE` may carry no `guild_id`: the guild fills it in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledEvent {
    pub id: Snowflake,
    #[serde(default)]
    pub guild_id: Option<Snowflake>,
    /// The voice or stage channel of the event; `None` for an external one.
    #[serde(default)]
    pub channel_id: Option<Snowflake>,
    #[serde(default)]
    pub creator_id: Option<Snowflake>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    /// ISO-8601 timestamp.
    #[serde(default, deserialize_with = "null_as_default")]
    pub scheduled_start_time: String,
    /// ISO-8601 timestamp; an event may have no planned end.
    #[serde(default)]
    pub scheduled_end_time: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub status: ScheduledEventStatus,
    #[serde(default, deserialize_with = "null_as_default")]
    pub entity_type: ScheduledEventKind,
    #[serde(default)]
    pub entity_metadata: Option<ScheduledEventMetadata>,
    /// How many users are interested.
    #[serde(default)]
    pub user_count: Option<u64>,
    #[serde(default)]
    pub creator: Option<User>,
}

impl ScheduledEvent {
    /// Where an external event takes place.
    pub fn location(&self) -> Option<&str> {
        self.entity_metadata
            .as_ref()
            .and_then(|m| m.location.as_deref())
            .filter(|l| !l.is_empty())
    }
}

/// `GUILD_SCHEDULED_EVENT_USER_ADD` and `_REMOVE`: someone became (or stopped being)
/// interested in an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledEventUser {
    pub guild_scheduled_event_id: Snowflake,
    pub user_id: Snowflake,
    #[serde(default)]
    pub guild_id: Option<Snowflake>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_an_event_and_ignores_what_it_does_not_know() {
        let event: ScheduledEvent = serde_json::from_str(
            r#"{"id":"5","guild_id":"10","channel_id":"13","name":"Game night",
                "description":null,"scheduled_start_time":"2026-12-01T20:00:00+00:00",
                "scheduled_end_time":null,"status":1,"entity_type":2,"user_count":4,
                "recurrence_rule":{"frequency":3},"some_new_field":1}"#,
        )
        .unwrap();
        assert_eq!(event.id, Snowflake(5));
        assert_eq!(event.guild_id, Some(Snowflake(10)));
        assert_eq!(event.channel_id, Some(Snowflake(13)));
        assert_eq!(event.status, ScheduledEventStatus::Scheduled);
        assert_eq!(event.entity_type, ScheduledEventKind::Voice);
        assert_eq!(event.user_count, Some(4));
        assert_eq!(event.description, None);
    }

    #[test]
    fn an_external_event_has_a_location_and_no_channel() {
        let event: ScheduledEvent = serde_json::from_str(
            r#"{"id":"5","channel_id":null,"name":"Meetup","entity_type":3,
                "entity_metadata":{"location":"Café du coin"}}"#,
        )
        .unwrap();
        assert_eq!(event.channel_id, None);
        assert_eq!(event.entity_type, ScheduledEventKind::External);
        assert_eq!(event.location(), Some("Café du coin"));
    }

    #[test]
    fn an_empty_location_is_no_location() {
        let event: ScheduledEvent =
            serde_json::from_str(r#"{"id":"5","entity_metadata":{"location":""}}"#).unwrap();
        assert_eq!(event.location(), None);
    }

    #[test]
    fn missing_or_null_fields_do_not_fail() {
        let event: ScheduledEvent =
            serde_json::from_str(r#"{"id":"5","name":null,"status":null}"#).unwrap();
        assert_eq!(event.name, "");
        assert_eq!(event.status, ScheduledEventStatus::Unknown(0));
    }

    #[test]
    fn unknown_values_are_preserved() {
        assert_eq!(
            ScheduledEventStatus::from(9),
            ScheduledEventStatus::Unknown(9)
        );
        assert_eq!(u8::from(ScheduledEventStatus::Unknown(9)), 9);
        assert_eq!(ScheduledEventKind::from(9), ScheduledEventKind::Unknown(9));
        assert_eq!(u8::from(ScheduledEventKind::External), 3);
    }

    #[test]
    fn only_scheduled_and_active_events_are_worth_showing() {
        assert!(ScheduledEventStatus::Scheduled.is_upcoming_or_live());
        assert!(ScheduledEventStatus::Active.is_upcoming_or_live());
        assert!(!ScheduledEventStatus::Completed.is_upcoming_or_live());
        assert!(!ScheduledEventStatus::Canceled.is_upcoming_or_live());
        assert!(!ScheduledEventStatus::Unknown(9).is_upcoming_or_live());
    }

    #[test]
    fn parses_who_became_interested() {
        let who: ScheduledEventUser = serde_json::from_str(
            r#"{"guild_scheduled_event_id":"5","user_id":"7","guild_id":"10"}"#,
        )
        .unwrap();
        assert_eq!(who.guild_scheduled_event_id, Snowflake(5));
        assert_eq!(who.user_id, Snowflake(7));
    }
}

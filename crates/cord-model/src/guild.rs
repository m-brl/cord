use serde::{Deserialize, Serialize};

use crate::serde_util::null_as_default;
use crate::{Channel, Member, Role, ScheduledEvent, Snowflake, VoiceState};

/// A guild (server).
///
/// User clients identify with the `CLIENT_STATE_V2` capability, which moves the scalar guild
/// fields under a `properties` object. Both shapes are accepted and normalized into this
/// flat struct; nested channels and threads get their `guild_id` filled in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "RawGuild")]
pub struct Guild {
    pub id: Snowflake,
    pub name: String,
    pub icon: Option<String>,
    pub owner_id: Option<Snowflake>,
    pub unavailable: bool,
    pub member_count: Option<u64>,
    pub channels: Vec<Channel>,
    pub threads: Vec<Channel>,
    pub roles: Vec<Role>,
    pub members: Vec<Member>,
    /// Who is connected to a voice channel, with `guild_id` filled in.
    pub voice_states: Vec<VoiceState>,
    /// The events announced in the guild, with `guild_id` filled in.
    pub scheduled_events: Vec<ScheduledEvent>,
}

#[derive(Deserialize)]
struct RawGuild {
    id: Snowflake,
    #[serde(default)]
    properties: Option<GuildProperties>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    owner_id: Option<Snowflake>,
    #[serde(default, deserialize_with = "null_as_default")]
    unavailable: bool,
    #[serde(default)]
    member_count: Option<u64>,
    #[serde(default, deserialize_with = "null_as_default")]
    channels: Vec<Channel>,
    #[serde(default, deserialize_with = "null_as_default")]
    threads: Vec<Channel>,
    #[serde(default, deserialize_with = "null_as_default")]
    roles: Vec<Role>,
    #[serde(default, deserialize_with = "null_as_default")]
    members: Vec<Member>,
    #[serde(default, deserialize_with = "null_as_default")]
    voice_states: Vec<VoiceState>,
    #[serde(default, deserialize_with = "null_as_default")]
    guild_scheduled_events: Vec<ScheduledEvent>,
}

#[derive(Deserialize, Default)]
struct GuildProperties {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    owner_id: Option<Snowflake>,
}

impl From<RawGuild> for Guild {
    fn from(raw: RawGuild) -> Self {
        let props = raw.properties.unwrap_or_default();
        let id = raw.id;
        let with_guild_id = |mut channels: Vec<Channel>| {
            for c in &mut channels {
                c.guild_id.get_or_insert(id);
            }
            channels
        };
        Self {
            id,
            name: props.name.or(raw.name).unwrap_or_default(),
            icon: props.icon.or(raw.icon),
            owner_id: props.owner_id.or(raw.owner_id),
            unavailable: raw.unavailable,
            member_count: raw.member_count,
            channels: with_guild_id(raw.channels),
            threads: with_guild_id(raw.threads),
            roles: raw.roles,
            members: raw.members,
            voice_states: raw
                .voice_states
                .into_iter()
                .map(|mut state| {
                    state.guild_id.get_or_insert(id);
                    state
                })
                .collect(),
            scheduled_events: raw
                .guild_scheduled_events
                .into_iter()
                .map(|mut event| {
                    event.guild_id.get_or_insert(id);
                    event
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_client_state_v2_shape() {
        let guild: Guild = serde_json::from_str(
            r#"{"id":"10","properties":{"name":"Rust","icon":null,"owner_id":"3"},
                "channels":[{"id":"11","type":0,"name":"general"}],"roles":[],"member_count":42}"#,
        )
        .unwrap();
        assert_eq!(guild.name, "Rust");
        assert_eq!(guild.owner_id, Some(Snowflake(3)));
        assert_eq!(guild.channels[0].guild_id, Some(Snowflake(10)));
        assert_eq!(guild.member_count, Some(42));
    }

    #[test]
    fn parses_flat_shape() {
        let guild: Guild =
            serde_json::from_str(r#"{"id":"10","name":"Flat","channels":null}"#).unwrap();
        assert_eq!(guild.name, "Flat");
        assert!(guild.channels.is_empty());
    }

    #[test]
    fn voice_states_get_the_guild_they_are_in() {
        let guild: Guild = serde_json::from_str(
            r#"{"id":"10","voice_states":[{"user_id":"7","channel_id":"13"}]}"#,
        )
        .unwrap();
        assert_eq!(guild.voice_states[0].guild_id, Some(Snowflake(10)));
    }

    #[test]
    fn scheduled_events_get_the_guild_they_are_in() {
        let guild: Guild = serde_json::from_str(
            r#"{"id":"10","guild_scheduled_events":[{"id":"5","name":"Game night"}]}"#,
        )
        .unwrap();
        assert_eq!(guild.scheduled_events[0].guild_id, Some(Snowflake(10)));
        let none: Guild =
            serde_json::from_str(r#"{"id":"10","guild_scheduled_events":null}"#).unwrap();
        assert!(none.scheduled_events.is_empty());
    }

    #[test]
    fn parses_unavailable_guild() {
        let guild: Guild = serde_json::from_str(r#"{"id":"10","unavailable":true}"#).unwrap();
        assert!(guild.unavailable);
    }
}

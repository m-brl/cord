//! Dispatch decoding: `(t, d)` → typed [`Event`].
//!
//! A payload that fails to decode becomes [`Event::Unknown`] instead of an error, so a
//! Discord-side schema change degrades one event rather than the whole connection.

use cord_model::Event;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;

/// Decodes a dispatch event.
pub fn decode(name: &str, raw: Box<RawValue>) -> Event {
    fn parse<T: DeserializeOwned>(raw: &RawValue) -> Result<T, serde_json::Error> {
        serde_json::from_str(raw.get())
    }

    let result = match name {
        "READY" => parse(&raw).map(Event::Ready),
        "READY_SUPPLEMENTAL" => parse(&raw).map(Event::ReadySupplemental),
        "RESUMED" => Ok(Event::Resumed),
        "USER_UPDATE" => parse(&raw).map(Event::UserUpdate),
        "GUILD_CREATE" => parse(&raw).map(Event::GuildCreate),
        "GUILD_UPDATE" => parse(&raw).map(Event::GuildUpdate),
        "GUILD_DELETE" => parse(&raw).map(Event::GuildDelete),
        "GUILD_MEMBER_UPDATE" => parse(&raw).map(Event::GuildMemberUpdate),
        "GUILD_MEMBER_LIST_UPDATE" => parse(&raw).map(Event::GuildMemberListUpdate),
        "CHANNEL_CREATE" => parse(&raw).map(Event::ChannelCreate),
        "CHANNEL_UPDATE" => parse(&raw).map(Event::ChannelUpdate),
        "CHANNEL_DELETE" => parse(&raw).map(Event::ChannelDelete),
        "THREAD_CREATE" => parse(&raw).map(Event::ThreadCreate),
        "THREAD_UPDATE" => parse(&raw).map(Event::ThreadUpdate),
        "THREAD_DELETE" => parse(&raw).map(Event::ThreadDelete),
        "THREAD_MEMBER_UPDATE" => parse(&raw).map(Event::ThreadMemberUpdate),
        "THREAD_MEMBERS_UPDATE" => parse(&raw).map(Event::ThreadMembersUpdate),
        "THREAD_LIST_SYNC" => parse(&raw).map(Event::ThreadListSync),
        "MESSAGE_CREATE" => parse(&raw).map(Event::MessageCreate),
        "MESSAGE_UPDATE" => parse(&raw).map(Event::MessageUpdate),
        "MESSAGE_DELETE" => parse(&raw).map(Event::MessageDelete),
        "MESSAGE_DELETE_BULK" => parse(&raw).map(Event::MessageDeleteBulk),
        "MESSAGE_ACK" => parse(&raw).map(Event::MessageAck),
        "TYPING_START" => parse(&raw).map(Event::TypingStart),
        "PRESENCE_UPDATE" => parse(&raw).map(Event::PresenceUpdate),
        "VOICE_STATE_UPDATE" => parse(&raw).map(Event::VoiceStateUpdate),
        "GUILD_SCHEDULED_EVENT_CREATE" => parse(&raw).map(Event::ScheduledEventCreate),
        "GUILD_SCHEDULED_EVENT_UPDATE" => parse(&raw).map(Event::ScheduledEventUpdate),
        "GUILD_SCHEDULED_EVENT_DELETE" => parse(&raw).map(Event::ScheduledEventDelete),
        "GUILD_SCHEDULED_EVENT_USER_ADD" => parse(&raw).map(Event::ScheduledEventUserAdd),
        "GUILD_SCHEDULED_EVENT_USER_REMOVE" => parse(&raw).map(Event::ScheduledEventUserRemove),
        _ => {
            return Event::Unknown {
                name: name.to_owned(),
                raw,
            };
        }
    };

    result.unwrap_or_else(|error| {
        tracing::warn!(event = name, %error, "failed to decode dispatch, passing it through raw");
        Event::Unknown {
            name: name.to_owned(),
            raw,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(s: &str) -> Box<RawValue> {
        RawValue::from_string(s.to_owned()).unwrap()
    }

    #[test]
    fn decodes_known_event() {
        let event = decode("MESSAGE_DELETE", raw(r#"{"id":"1","channel_id":"2"}"#));
        assert!(matches!(event, Event::MessageDelete(d) if d.id.get() == 1));
    }

    #[test]
    fn decodes_a_voice_state_update() {
        let event = decode(
            "VOICE_STATE_UPDATE",
            raw(r#"{"user_id":"7","guild_id":"10","channel_id":null}"#),
        );
        assert!(matches!(event, Event::VoiceStateUpdate(s) if s.user_id.get() == 7));
    }

    #[test]
    fn decodes_the_scheduled_event_dispatches() {
        let event = decode(
            "GUILD_SCHEDULED_EVENT_CREATE",
            raw(r#"{"id":"5","guild_id":"10","name":"Game night"}"#),
        );
        assert!(matches!(event, Event::ScheduledEventCreate(e) if e.id.get() == 5));
        let event = decode(
            "GUILD_SCHEDULED_EVENT_UPDATE",
            raw(r#"{"id":"5","guild_id":"10","status":2}"#),
        );
        assert!(matches!(event, Event::ScheduledEventUpdate(e) if e.id.get() == 5));
        let event = decode(
            "GUILD_SCHEDULED_EVENT_DELETE",
            raw(r#"{"id":"5","guild_id":"10"}"#),
        );
        assert!(matches!(event, Event::ScheduledEventDelete(e) if e.id.get() == 5));
        let who = r#"{"guild_scheduled_event_id":"5","user_id":"7","guild_id":"10"}"#;
        let event = decode("GUILD_SCHEDULED_EVENT_USER_ADD", raw(who));
        assert!(matches!(event, Event::ScheduledEventUserAdd(w) if w.user_id.get() == 7));
        let event = decode("GUILD_SCHEDULED_EVENT_USER_REMOVE", raw(who));
        assert!(matches!(event, Event::ScheduledEventUserRemove(w) if w.user_id.get() == 7));
    }

    #[test]
    fn unknown_name_passes_through() {
        let event = decode("BRAND_NEW_EVENT", raw("{}"));
        assert_eq!(event.name(), "BRAND_NEW_EVENT");
    }

    #[test]
    fn malformed_known_event_becomes_unknown() {
        let event = decode("MESSAGE_DELETE", raw(r#"{"nope":true}"#));
        assert!(matches!(event, Event::Unknown { ref name, .. } if name == "MESSAGE_DELETE"));
    }
}

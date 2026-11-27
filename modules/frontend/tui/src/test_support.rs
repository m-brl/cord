//! Shared test fixture: a cache filled from a READY payload.

use cord_core::cache::{ApplyEvent, Cache};
use cord_core::model::{Event, Message, Snowflake};
use serde_json::json;

pub const ME: Snowflake = Snowflake(1);
pub const GUILD: Snowflake = Snowflake(10);
pub const GENERAL: Snowflake = Snowflake(11);
pub const RANDOM: Snowflake = Snowflake(12);
pub const VOICE: Snowflake = Snowflake(13);
pub const JOINED: Snowflake = Snowflake(16);
pub const POST: Snowflake = Snowflake(15);
pub const DM: Snowflake = Snowflake(20);

pub fn cache() -> Cache {
    let ready = serde_json::from_value(json!({
        "v": 9,
        "user": {"id": "1", "username": "me"},
        "session_id": "s",
        "guilds": [{
            "id": "10",
            "properties": {"name": "My Guild"},
            "channels": [
                {"id": "12", "type": 0, "name": "random", "position": 1, "last_message_id": "100"},
                {"id": "11", "type": 0, "name": "general", "position": 0, "last_message_id": "50"},
                {"id": "13", "type": 2, "name": "Voice", "position": 2},
                {"id": "14", "type": 15, "name": "help", "position": 3}
            ],
            "threads": [
                {"id": "15", "type": 11, "name": "my question", "parent_id": "14", "last_message_id": "60"},
                {"id": "16", "type": 11, "name": "side talk", "parent_id": "11", "last_message_id": "55", "member": {"flags": 0}},
                {"id": "17", "type": 11, "name": "not mine", "parent_id": "11"}
            ],
            "roles": []
        }],
        "private_channels": [
            {"id": "20", "type": 1, "recipient_ids": ["2"], "last_message_id": "30"}
        ],
        "users": [{"id": "2", "username": "friend", "global_name": "Friend"}],
        "merged_members": [[{"user_id": "1", "nick": "MeNick", "roles": []}]],
        "read_state": {"version": 1, "entries": [
            {"id": "11", "last_message_id": "50", "mention_count": 0},
            {"id": "12", "last_message_id": "90", "mention_count": 2}
        ]}
    }))
    .expect("valid READY fixture");
    let mut cache = Cache::new();
    cache.apply(&Event::Ready(Box::new(ready)));
    cache
}

pub fn message(
    channel: Snowflake,
    guild: Option<Snowflake>,
    author: u64,
    content: &str,
) -> Message {
    serde_json::from_value(json!({
        "id": "500",
        "channel_id": channel,
        "guild_id": guild,
        "author": {"id": author.to_string(), "username": format!("user{author}")},
        "content": content,
        "timestamp": "2026-01-01T12:34:56+00:00"
    }))
    .expect("valid message fixture")
}

use serde::{Deserialize, Serialize};

use crate::serde_util::null_as_default;
use crate::{Member, Snowflake, User};

/// A file attached to a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub id: Snowflake,
    #[serde(default)]
    pub filename: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub size: u64,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub proxy_url: Option<String>,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
}

/// A rich embed. Only the commonly rendered fields are kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Embed {
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub color: Option<u32>,
}

/// Reference to another message (reply, crosspost, forward).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageReference {
    #[serde(default)]
    pub message_id: Option<Snowflake>,
    #[serde(default)]
    pub channel_id: Option<Snowflake>,
    #[serde(default)]
    pub guild_id: Option<Snowflake>,
}

/// A message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub id: Snowflake,
    pub channel_id: Snowflake,
    #[serde(default)]
    pub guild_id: Option<Snowflake>,
    pub author: User,
    #[serde(default)]
    pub member: Option<Member>,
    #[serde(default)]
    pub content: String,
    /// ISO-8601 timestamp.
    #[serde(default)]
    pub timestamp: String,
    #[serde(default)]
    pub edited_timestamp: Option<String>,
    /// Message type (0 = default, 19 = reply, …).
    #[serde(default, rename = "type")]
    pub kind: u8,
    #[serde(default, deserialize_with = "null_as_default")]
    pub tts: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub mention_everyone: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub mentions: Vec<User>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub mention_roles: Vec<Snowflake>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub attachments: Vec<Attachment>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub embeds: Vec<Embed>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub pinned: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub flags: u64,
    /// Client-generated nonce (string or integer), echoed back by the gateway.
    #[serde(default)]
    pub nonce: Option<serde_json::Value>,
    #[serde(default)]
    pub message_reference: Option<MessageReference>,
    #[serde(default)]
    pub referenced_message: Option<Box<Message>>,
}

/// A partial message, as sent by `MESSAGE_UPDATE` for embed-only updates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartialMessage {
    pub id: Snowflake,
    pub channel_id: Snowflake,
    #[serde(default)]
    pub guild_id: Option<Snowflake>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub edited_timestamp: Option<String>,
    #[serde(default)]
    pub attachments: Option<Vec<Attachment>>,
    #[serde(default)]
    pub embeds: Option<Vec<Embed>>,
    #[serde(default)]
    pub pinned: Option<bool>,
    #[serde(default)]
    pub flags: Option<u64>,
}

impl Message {
    /// Applies the fields present in a partial update.
    pub fn apply_update(&mut self, update: &PartialMessage) {
        if let Some(content) = &update.content {
            self.content.clone_from(content);
        }
        if update.edited_timestamp.is_some() {
            self.edited_timestamp.clone_from(&update.edited_timestamp);
        }
        if let Some(attachments) = &update.attachments {
            self.attachments.clone_from(attachments);
        }
        if let Some(embeds) = &update.embeds {
            self.embeds.clone_from(embeds);
        }
        if let Some(pinned) = update.pinned {
            self.pinned = pinned;
        }
        if let Some(flags) = update.flags {
            self.flags = flags;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MESSAGE: &str = r#"{
        "id":"100","channel_id":"5","author":{"id":"1","username":"alice"},
        "content":"hello","timestamp":"2025-01-01T00:00:00+00:00","edited_timestamp":null,
        "type":0,"tts":false,"mentions":[],"attachments":[],"embeds":[],"nonce":"123",
        "some_future_field":{"x":1}
    }"#;

    #[test]
    fn parses_message_and_ignores_unknown_fields() {
        let msg: Message = serde_json::from_str(MESSAGE).unwrap();
        assert_eq!(msg.content, "hello");
        assert_eq!(msg.author.username, "alice");
        assert_eq!(msg.nonce, Some(serde_json::json!("123")));
    }

    #[test]
    fn apply_update_only_touches_present_fields() {
        let mut msg: Message = serde_json::from_str(MESSAGE).unwrap();
        let update: PartialMessage = serde_json::from_str(
            r#"{"id":"100","channel_id":"5","embeds":[{"type":"link","title":"T"}]}"#,
        )
        .unwrap();
        msg.apply_update(&update);
        assert_eq!(msg.content, "hello");
        assert_eq!(msg.embeds[0].title.as_deref(), Some("T"));
    }
}

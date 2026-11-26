use serde::{Deserialize, Serialize};

use crate::Snowflake;
use crate::serde_util::null_as_default;

/// Online status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Online,
    Idle,
    Dnd,
    Invisible,
    #[default]
    Offline,
    #[serde(other)]
    Unknown,
}

/// A rich presence activity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    #[serde(default)]
    pub name: String,
    /// 0 playing, 1 streaming, 2 listening, 3 watching, 4 custom, 5 competing.
    #[serde(default, rename = "type")]
    pub kind: u8,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub details: Option<String>,
}

/// The partial user carried by presence payloads (often only the id).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresenceUser {
    pub id: Snowflake,
}

/// A user's presence, globally (friends) or in a guild.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presence {
    /// Full payloads embed `user`; deduplicated ones (READY_SUPPLEMENTAL) use `user_id`.
    #[serde(default)]
    pub user: Option<PresenceUser>,
    #[serde(default)]
    pub user_id: Option<Snowflake>,
    #[serde(default)]
    pub guild_id: Option<Snowflake>,
    #[serde(default)]
    pub status: Status,
    #[serde(default, deserialize_with = "null_as_default")]
    pub activities: Vec<Activity>,
}

impl Presence {
    pub fn user_id(&self) -> Option<Snowflake> {
        self.user.as_ref().map(|u| u.id).or(self.user_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_status_does_not_fail() {
        let p: Presence =
            serde_json::from_str(r#"{"user":{"id":"1"},"status":"brand_new_status"}"#).unwrap();
        assert_eq!(p.status, Status::Unknown);
        assert_eq!(p.user_id(), Some(Snowflake(1)));
    }
}

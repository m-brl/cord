use serde::{Deserialize, Serialize};

use crate::serde_util::null_as_default;
use crate::{Member, Snowflake};

/// A Discord user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: Snowflake,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub global_name: Option<String>,
    /// Legacy discriminator; `"0"` for migrated usernames.
    #[serde(default)]
    pub discriminator: Option<String>,
    #[serde(default)]
    pub avatar: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub bot: bool,
    /// Only on the `mentions` of a server message: the mentioned person's membership,
    /// with the nickname they have there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<Box<Member>>,
}

impl User {
    /// The name to display: global display name, or username as a fallback.
    pub fn display_name(&self) -> &str {
        self.global_name.as_deref().unwrap_or(&self.username)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mention_carries_the_nickname_of_the_server() {
        let user: User = serde_json::from_str(
            r#"{"id":"1","username":"alice","member":{"nick":"Al","roles":[]}}"#,
        )
        .unwrap();
        assert_eq!(user.member.unwrap().nick.as_deref(), Some("Al"));
    }

    #[test]
    fn display_name_prefers_global_name() {
        let user: User = serde_json::from_str(
            r#"{"id":"1","username":"alice","global_name":"Alice","discriminator":"0","avatar":null}"#,
        )
        .unwrap();
        assert_eq!(user.display_name(), "Alice");
    }

    #[test]
    fn display_name_falls_back_to_username() {
        let user: User = serde_json::from_str(r#"{"id":"1","username":"bob","bot":null}"#).unwrap();
        assert_eq!(user.display_name(), "bob");
        assert!(!user.bot);
    }
}

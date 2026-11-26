use serde::{Deserialize, Serialize};

use crate::serde_util::null_as_default;
use crate::{Snowflake, User};

/// A guild member.
///
/// In regular payloads the user is embedded (`user`); in the user-account READY
/// (`merged_members`) users are deduplicated and only `user_id` is present.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    #[serde(default)]
    pub user: Option<User>,
    #[serde(default)]
    pub user_id: Option<Snowflake>,
    #[serde(default)]
    pub guild_id: Option<Snowflake>,
    #[serde(default)]
    pub nick: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub roles: Vec<Snowflake>,
    #[serde(default)]
    pub joined_at: Option<String>,
}

impl Member {
    /// The member's user id, whichever form the payload used.
    pub fn user_id(&self) -> Option<Snowflake> {
        self.user.as_ref().map(|u| u.id).or(self.user_id)
    }
}

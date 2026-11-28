use serde::{Deserialize, Serialize};

use crate::serde_util::null_as_default;
use crate::{Member, Snowflake};

/// Where a user is in voice: the channel they are connected to and how they are set up.
///
/// `channel_id` is `None` in a `VOICE_STATE_UPDATE` that says the user left. The
/// `voice_states` of a `GUILD_CREATE` carry no `guild_id`: the guild fills it in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceState {
    pub user_id: Snowflake,
    #[serde(default)]
    pub guild_id: Option<Snowflake>,
    #[serde(default)]
    pub channel_id: Option<Snowflake>,
    #[serde(default)]
    pub session_id: Option<String>,
    /// Muted by a server moderator.
    #[serde(default, deserialize_with = "null_as_default")]
    pub mute: bool,
    /// Deafened by a server moderator.
    #[serde(default, deserialize_with = "null_as_default")]
    pub deaf: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub self_mute: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub self_deaf: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub self_video: bool,
    /// Sharing their screen.
    #[serde(default, deserialize_with = "null_as_default")]
    pub self_stream: bool,
    /// Not allowed to speak on a stage.
    #[serde(default, deserialize_with = "null_as_default")]
    pub suppress: bool,
    /// Present in a `VOICE_STATE_UPDATE`, so that the name of a user we have not met yet
    /// can be shown.
    #[serde(default)]
    pub member: Option<Box<Member>>,
}

impl VoiceState {
    /// Muted, by themselves or by a moderator.
    pub fn is_muted(&self) -> bool {
        self.mute || self.self_mute || self.suppress
    }

    /// Deafened, by themselves or by a moderator.
    pub fn is_deafened(&self) -> bool {
        self.deaf || self.self_deaf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_state_of_a_guild_create() {
        let state: VoiceState = serde_json::from_str(
            r#"{"user_id":"7","channel_id":"13","self_mute":true,"self_deaf":null,
                "session_id":"abc","some_new_field":1}"#,
        )
        .unwrap();
        assert_eq!(state.user_id, Snowflake(7));
        assert_eq!(state.channel_id, Some(Snowflake(13)));
        assert_eq!(state.guild_id, None);
        assert!(state.is_muted());
        assert!(!state.is_deafened());
    }

    #[test]
    fn a_null_channel_means_the_user_left() {
        let state: VoiceState =
            serde_json::from_str(r#"{"user_id":"7","guild_id":"10","channel_id":null}"#).unwrap();
        assert_eq!(state.channel_id, None);
    }

    #[test]
    fn a_moderator_mute_or_a_stage_suppression_counts_as_muted() {
        let state: VoiceState =
            serde_json::from_str(r#"{"user_id":"7","channel_id":"13","mute":true}"#).unwrap();
        assert!(state.is_muted());
        let state: VoiceState =
            serde_json::from_str(r#"{"user_id":"7","channel_id":"13","suppress":true}"#).unwrap();
        assert!(state.is_muted());
        let state: VoiceState =
            serde_json::from_str(r#"{"user_id":"7","channel_id":"13","deaf":true}"#).unwrap();
        assert!(state.is_deafened());
    }
}

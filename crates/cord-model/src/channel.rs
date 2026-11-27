use serde::{Deserialize, Serialize};

use crate::serde_util::{null_as_default, permissions};
use crate::{Snowflake, User};

/// Channel kinds. Unknown values are preserved rather than rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
pub enum ChannelType {
    GuildText,
    Dm,
    GuildVoice,
    GroupDm,
    GuildCategory,
    GuildAnnouncement,
    AnnouncementThread,
    PublicThread,
    PrivateThread,
    GuildStageVoice,
    GuildDirectory,
    GuildForum,
    GuildMedia,
    Unknown(u8),
}

impl From<u8> for ChannelType {
    fn from(v: u8) -> Self {
        match v {
            0 => Self::GuildText,
            1 => Self::Dm,
            2 => Self::GuildVoice,
            3 => Self::GroupDm,
            4 => Self::GuildCategory,
            5 => Self::GuildAnnouncement,
            10 => Self::AnnouncementThread,
            11 => Self::PublicThread,
            12 => Self::PrivateThread,
            13 => Self::GuildStageVoice,
            14 => Self::GuildDirectory,
            15 => Self::GuildForum,
            16 => Self::GuildMedia,
            other => Self::Unknown(other),
        }
    }
}

impl From<ChannelType> for u8 {
    fn from(v: ChannelType) -> Self {
        match v {
            ChannelType::GuildText => 0,
            ChannelType::Dm => 1,
            ChannelType::GuildVoice => 2,
            ChannelType::GroupDm => 3,
            ChannelType::GuildCategory => 4,
            ChannelType::GuildAnnouncement => 5,
            ChannelType::AnnouncementThread => 10,
            ChannelType::PublicThread => 11,
            ChannelType::PrivateThread => 12,
            ChannelType::GuildStageVoice => 13,
            ChannelType::GuildDirectory => 14,
            ChannelType::GuildForum => 15,
            ChannelType::GuildMedia => 16,
            ChannelType::Unknown(other) => other,
        }
    }
}

impl ChannelType {
    pub fn is_private(self) -> bool {
        matches!(self, Self::Dm | Self::GroupDm)
    }

    pub fn is_thread(self) -> bool {
        matches!(
            self,
            Self::AnnouncementThread | Self::PublicThread | Self::PrivateThread
        )
    }

    /// Whether messages can be read and sent in this channel directly.
    pub fn is_text_based(self) -> bool {
        matches!(
            self,
            Self::GuildText
                | Self::Dm
                | Self::GroupDm
                | Self::GuildAnnouncement
                | Self::AnnouncementThread
                | Self::PublicThread
                | Self::PrivateThread
                | Self::GuildVoice
                | Self::GuildStageVoice
        )
    }
}

/// A permission overwrite on a channel (for a role or a member).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionOverwrite {
    pub id: Snowflake,
    /// 0 = role, 1 = member.
    #[serde(rename = "type")]
    pub kind: u8,
    #[serde(default, deserialize_with = "permissions")]
    pub allow: u64,
    #[serde(default, deserialize_with = "permissions")]
    pub deny: u64,
}

/// A guild channel, DM or group DM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Channel {
    pub id: Snowflake,
    #[serde(rename = "type")]
    pub kind: ChannelType,
    /// Absent when the channel is nested in a guild payload; stores fill it in.
    #[serde(default)]
    pub guild_id: Option<Snowflake>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub position: Option<i32>,
    #[serde(default)]
    pub parent_id: Option<Snowflake>,
    #[serde(default)]
    pub last_message_id: Option<Snowflake>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub nsfw: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub permission_overwrites: Vec<PermissionOverwrite>,
    /// Full recipients (regular DM payloads).
    #[serde(default, deserialize_with = "null_as_default")]
    pub recipients: Vec<User>,
    /// Recipient ids only (user-account READY with deduplicated users).
    #[serde(default, deserialize_with = "null_as_default")]
    pub recipient_ids: Vec<Snowflake>,
    /// Our own membership of a thread; present only on threads we have joined.
    #[serde(default)]
    pub member: Option<ThreadMember>,
}

/// A thread member. On [`Channel::member`] and in `THREAD_MEMBER_UPDATE` it is the
/// current user's own membership; the other fields are only set in event payloads.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ThreadMember {
    /// The thread's id.
    #[serde(default)]
    pub id: Option<Snowflake>,
    #[serde(default)]
    pub user_id: Option<Snowflake>,
    #[serde(default)]
    pub guild_id: Option<Snowflake>,
    #[serde(default)]
    pub flags: u64,
}

impl Channel {
    /// Whether this is a thread the current user has joined.
    pub fn is_joined_thread(&self) -> bool {
        self.kind.is_thread() && self.member.is_some()
    }

    /// Ids of the DM recipients, whichever form the payload used.
    pub fn recipient_ids(&self) -> Vec<Snowflake> {
        if self.recipient_ids.is_empty() {
            self.recipients.iter().map(|u| u.id).collect()
        } else {
            self.recipient_ids.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_channel_type_is_preserved() {
        let channel: Channel = serde_json::from_str(r#"{"id":"1","type":99}"#).unwrap();
        assert_eq!(channel.kind, ChannelType::Unknown(99));
        assert_eq!(serde_json::to_value(channel.kind).unwrap(), 99);
    }

    #[test]
    fn dm_with_deduplicated_recipients() {
        let channel: Channel = serde_json::from_str(
            r#"{"id":"1","type":1,"recipient_ids":["7"],"last_message_id":null}"#,
        )
        .unwrap();
        assert!(channel.kind.is_private());
        assert_eq!(channel.recipient_ids(), vec![Snowflake(7)]);
    }
}

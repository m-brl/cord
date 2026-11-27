//! `GUILD_MEMBER_LIST_UPDATE`: the member sidebar of a channel, sent in ranges to the
//! clients that subscribed to it (see the guild subscription of `cord-core`).

use serde::{Deserialize, Serialize};

use crate::serde_util::null_as_default;
use crate::{Presence, Snowflake, User};

/// A heading of the list: a role, "online" or "offline", with how many members it holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberListGroup {
    /// A role id, `online` or `offline`.
    pub id: String,
    #[serde(default)]
    pub count: u32,
}

/// A member as listed: its user is embedded, as is its presence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedMember {
    #[serde(default)]
    pub user: Option<User>,
    #[serde(default)]
    pub nick: Option<String>,
    #[serde(default)]
    pub presence: Option<Presence>,
}

impl ListedMember {
    pub fn user_id(&self) -> Option<Snowflake> {
        self.user.as_ref().map(|u| u.id)
    }

    /// Nickname, else global name, else username.
    pub fn display_name(&self) -> Option<&str> {
        self.nick
            .as_deref()
            .filter(|nick| !nick.is_empty())
            .or_else(|| self.user.as_ref().map(User::display_name))
    }
}

/// One row of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemberListItem {
    Group(MemberListGroup),
    Member(Box<ListedMember>),
}

/// A change of the list. Ranges are inclusive indexes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "UPPERCASE")]
pub enum MemberListOp {
    /// The content of a range.
    Sync {
        range: [u32; 2],
        #[serde(default, deserialize_with = "null_as_default")]
        items: Vec<MemberListItem>,
    },
    Update {
        index: u32,
        item: MemberListItem,
    },
    Insert {
        index: u32,
        item: MemberListItem,
    },
    Delete {
        index: u32,
    },
    /// The range is stale: forget it.
    Invalidate {
        range: [u32; 2],
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuildMemberListUpdate {
    pub guild_id: Snowflake,
    /// Which list this is: `everyone`, or a hash of the channel permissions. Channels
    /// that the same people can see share a list.
    pub id: String,
    #[serde(default)]
    pub member_count: u32,
    #[serde(default)]
    pub online_count: u32,
    #[serde(default, deserialize_with = "null_as_default")]
    pub groups: Vec<MemberListGroup>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub ops: Vec<MemberListOp>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_sync_and_tolerates_unknown_ops() {
        let update: GuildMemberListUpdate = serde_json::from_str(
            r#"{
                "guild_id":"10","id":"everyone","member_count":3,"online_count":1,
                "groups":[{"id":"online","count":1},{"id":"offline","count":2}],
                "ops":[
                    {"op":"SYNC","range":[0,99],"items":[
                        {"group":{"id":"online","count":1}},
                        {"member":{"user":{"id":"2","username":"friend"},"nick":"Fri",
                                   "roles":[],"presence":{"status":"online","activities":[]}}}
                    ]},
                    {"op":"DELETE","index":4},
                    {"op":"SOMETHING_NEW","x":1}
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(update.groups.len(), 2);
        let MemberListOp::Sync { range, items } = &update.ops[0] else {
            panic!("not a sync: {:?}", update.ops[0]);
        };
        assert_eq!(*range, [0, 99]);
        let MemberListItem::Member(member) = &items[1] else {
            panic!("not a member");
        };
        assert_eq!(member.user_id(), Some(Snowflake(2)));
        assert_eq!(member.display_name(), Some("Fri"));
        assert_eq!(update.ops[1], MemberListOp::Delete { index: 4 });
        assert_eq!(update.ops[2], MemberListOp::Unknown);
    }
}

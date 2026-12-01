//! Invites: a code that lets an account join a guild.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{Channel, Snowflake};

/// The code of an invite, safe to put in a URL path.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InviteCode(String);

impl InviteCode {
    /// Reads the code out of what the user gave: the code itself, or a link that ends
    /// with it (`https://discord.gg/abc`, `discord.com/invite/abc?event=1`).
    ///
    /// The code is the last segment of the path, query and fragment left out. `None`
    /// when that segment is empty or holds anything but ASCII letters, digits and `-`
    /// (the characters of invite and vanity codes).
    pub fn parse(input: &str) -> Option<Self> {
        let path = input.trim().split(['?', '#']).next().unwrap_or_default();
        let code = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or_default();
        let valid =
            !code.is_empty() && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        valid.then(|| Self(code.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for InviteCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An invite, as resolved before joining or returned once joined.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invite {
    pub code: String,
    /// The guild it leads to; absent for a group DM invite.
    #[serde(default)]
    pub guild: Option<InviteGuild>,
    /// The channel it opens on (only `id`, `type` and `name` are filled in).
    #[serde(default)]
    pub channel: Option<Channel>,
    #[serde(default)]
    pub approximate_member_count: Option<u64>,
    #[serde(default)]
    pub approximate_presence_count: Option<u64>,
    /// Set once joined: whether the account was not a member yet.
    #[serde(default)]
    pub new_member: Option<bool>,
}

impl Invite {
    /// What the invite leads to, as shown to the user.
    pub fn target_name(&self) -> &str {
        self.guild
            .as_ref()
            .map(|guild| guild.name.as_str())
            .or_else(|| self.channel.as_ref().and_then(|c| c.name.as_deref()))
            .unwrap_or(&self.code)
    }
}

/// The part of a guild an invite shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InviteGuild {
    pub id: Snowflake,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ChannelType;

    fn code(input: &str) -> Option<String> {
        InviteCode::parse(input).map(|code| code.to_string())
    }

    #[test]
    fn reads_the_code_from_a_code_or_a_link() {
        assert_eq!(code("abc-DEF9").as_deref(), Some("abc-DEF9"));
        assert_eq!(code("  abc  ").as_deref(), Some("abc"));
        assert_eq!(code("https://discord.gg/abc").as_deref(), Some("abc"));
        assert_eq!(code("discord.gg/abc/").as_deref(), Some("abc"));
        assert_eq!(
            code("https://discord.com/invite/abc?event=12#x").as_deref(),
            Some("abc")
        );
    }

    #[test]
    fn refuses_what_cannot_be_a_code() {
        for input in [
            "",
            "   ",
            "https://discord.gg/",
            "a b",
            "../x/..",
            "ab%2F",
            "é",
        ] {
            assert_eq!(code(input), None, "{input:?}");
        }
    }

    #[test]
    fn tolerates_partial_and_unknown_fields() {
        let invite: Invite = serde_json::from_str(
            r#"{"code":"abc","type":0,"guild":{"id":"10","name":"Rust","features":[]},
                "channel":{"id":"11","type":0,"name":"general"},
                "approximate_member_count":42,"some_new_field":true}"#,
        )
        .unwrap();
        assert_eq!(invite.target_name(), "Rust");
        assert_eq!(invite.guild.as_ref().unwrap().id, Snowflake(10));
        let channel = invite.channel.unwrap();
        assert_eq!(channel.kind, ChannelType::GuildText);
        assert_eq!(invite.approximate_member_count, Some(42));
        assert_eq!(invite.new_member, None);

        let bare: Invite = serde_json::from_str(r#"{"code":"abc"}"#).unwrap();
        assert_eq!(bare.target_name(), "abc");
    }
}

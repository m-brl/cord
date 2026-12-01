//! `X-Context-Properties` header: where in its interface the web client started an
//! action. Sent with some requests, such as joining a guild through an invite.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;

/// The location the web client names when an invite is accepted from its "join a
/// server" window, the one a pasted invite link goes through.
pub const JOIN_GUILD: &str = "Join Guild";

#[derive(Serialize)]
struct Location<'a> {
    location: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    location_guild_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    location_channel_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    location_channel_type: Option<u8>,
}

/// The header value for joining through an invite to `guild_id`, which opens on
/// `channel` (its id and type), as far as the resolved invite tells them.
pub fn join_guild(guild_id: Option<u64>, channel: Option<(u64, u8)>) -> String {
    encode(&Location {
        location: JOIN_GUILD,
        location_guild_id: guild_id.map(|id| id.to_string()),
        location_channel_id: channel.map(|(id, _)| id.to_string()),
        location_channel_type: channel.map(|(_, kind)| kind),
    })
}

/// Compact JSON, then standard base64, like `X-Super-Properties`.
fn encode(location: &Location<'_>) -> String {
    let json = serde_json::to_vec(location).expect("context properties always serialize");
    STANDARD.encode(json)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn decode(header: &str) -> Value {
        serde_json::from_slice(&STANDARD.decode(header).unwrap()).unwrap()
    }

    #[test]
    fn names_the_guild_and_channel_as_strings() {
        assert_eq!(
            decode(&join_guild(Some(10), Some((11, 0)))),
            json!({
                "location": "Join Guild",
                "location_guild_id": "10",
                "location_channel_id": "11",
                "location_channel_type": 0
            })
        );
    }

    #[test]
    fn leaves_out_what_is_unknown() {
        assert_eq!(
            decode(&join_guild(None, None)),
            json!({"location": "Join Guild"})
        );
    }
}

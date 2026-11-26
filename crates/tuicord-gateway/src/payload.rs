//! Gateway frames: the incoming envelope and the outgoing commands.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use tuicord_identity::ClientProperties;
use tuicord_model::Snowflake;

use crate::Opcode;

/// An incoming frame. `d` is kept raw so it is decoded only once its type is known.
#[derive(Debug, Deserialize)]
pub struct GatewayPayload {
    pub op: Opcode,
    #[serde(default)]
    pub d: Option<Box<RawValue>>,
    #[serde(default)]
    pub s: Option<u64>,
    #[serde(default)]
    pub t: Option<String>,
}

/// An outgoing frame.
#[derive(Debug, Serialize)]
pub struct Outgoing<T> {
    pub op: Opcode,
    pub d: T,
}

impl<T: Serialize> Outgoing<T> {
    pub fn new(op: Opcode, d: T) -> Self {
        Self { op, d }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("outgoing payloads always serialize")
    }
}

/// `d` of HELLO.
#[derive(Debug, Deserialize)]
pub struct Hello {
    pub heartbeat_interval: u64,
}

/// The parts of READY the connection itself needs (decoded separately from the
/// full event so that a model change can never break resuming).
#[derive(Debug, Deserialize)]
pub struct ReadySession {
    pub session_id: String,
    #[serde(default)]
    pub resume_gateway_url: Option<String>,
}

/// `d` of IDENTIFY, in the exact shape the web client sends (no intents).
#[derive(Debug, Serialize)]
pub struct Identify<'a> {
    pub token: &'a str,
    pub capabilities: u64,
    pub properties: &'a ClientProperties,
    pub client_state: ClientState,
}

#[derive(Debug, Serialize, Default)]
pub struct ClientState {
    pub guild_versions: BTreeMap<String, u64>,
}

/// `d` of RESUME.
#[derive(Debug, Serialize)]
pub struct Resume<'a> {
    pub token: &'a str,
    pub session_id: &'a str,
    pub seq: u64,
}

/// HEARTBEAT frame (`d` is the last sequence number, or null).
pub fn heartbeat(seq: Option<u64>) -> String {
    Outgoing::new(Opcode::Heartbeat, seq).to_json()
}

/// Per-guild subscription options for op 37 (`GUILD_SUBSCRIPTIONS_BULK`).
#[derive(Debug, Clone, Serialize, Default)]
pub struct GuildSubscription {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub typing: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activities: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub threads: Option<bool>,
    /// Member list ranges per channel, e.g. `[[0, 99]]`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub channels: BTreeMap<Snowflake, Vec<[u32; 2]>>,
}

/// `d` of op 37.
#[derive(Debug, Clone, Serialize, Default)]
pub struct GuildSubscriptionsBulk {
    pub subscriptions: BTreeMap<Snowflake, GuildSubscription>,
}

/// `d` of op 34 (`REQUEST_LAST_MESSAGES`).
#[derive(Debug, Clone, Serialize)]
pub struct RequestLastMessages {
    pub guild_id: Snowflake,
    pub channel_ids: Vec<Snowflake>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dispatch_envelope() {
        let p: GatewayPayload =
            serde_json::from_str(r#"{"op":0,"s":3,"t":"MESSAGE_CREATE","d":{"x":1}}"#).unwrap();
        assert_eq!(p.op, Opcode::Dispatch);
        assert_eq!(p.s, Some(3));
        assert_eq!(p.d.unwrap().get(), r#"{"x":1}"#);
    }

    #[test]
    fn heartbeat_with_and_without_seq() {
        assert_eq!(heartbeat(Some(5)), r#"{"op":1,"d":5}"#);
        assert_eq!(heartbeat(None), r#"{"op":1,"d":null}"#);
    }

    #[test]
    fn subscription_uses_snowflake_keys() {
        let mut sub = GuildSubscriptionsBulk::default();
        sub.subscriptions.insert(
            Snowflake(1),
            GuildSubscription {
                typing: Some(true),
                ..Default::default()
            },
        );
        let json = Outgoing::new(Opcode::GuildSubscriptionsBulk, &sub).to_json();
        assert_eq!(
            json,
            r#"{"op":37,"d":{"subscriptions":{"1":{"typing":true}}}}"#
        );
    }
}

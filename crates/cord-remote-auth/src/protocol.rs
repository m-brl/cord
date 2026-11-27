//! Messages of the remote auth gateway (`op` names as in the web client).

use serde::{Deserialize, Serialize};

/// What the gateway sends.
#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Incoming {
    Hello {
        heartbeat_interval: u64,
        /// How long the QR code stays valid.
        timeout_ms: u64,
    },
    NonceProof {
        encrypted_nonce: String,
    },
    PendingRemoteInit {
        fingerprint: String,
    },
    PendingTicket {
        encrypted_user_payload: String,
    },
    PendingLogin {
        ticket: Option<String>,
    },
    Cancel,
    HeartbeatAck,
    #[serde(other)]
    Unknown,
}

/// What the client sends.
#[derive(Debug, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Outgoing<'a> {
    Init { encoded_public_key: &'a str },
    NonceProof { nonce: &'a str },
    Heartbeat,
}

/// The user who scanned the code, from `id:discriminator:avatar:username`.
pub fn parse_user_record(record: &str) -> Option<String> {
    let mut parts = record.splitn(4, ':');
    let (id, discriminator, _avatar, name) =
        (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(id) || !digits(discriminator) || name.is_empty() {
        return None;
    }
    // Accounts with a new username have the discriminator 0.
    Some(if discriminator == "0" {
        name.to_owned()
    } else {
        format!("{name}#{discriminator:0>4}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_messages_and_ignores_unknown_ones() {
        let hello: Incoming = serde_json::from_str(
            r#"{"op":"hello","heartbeat_interval":41250,"timeout_ms":120000}"#,
        )
        .unwrap();
        assert!(matches!(
            hello,
            Incoming::Hello {
                heartbeat_interval: 41250,
                timeout_ms: 120_000
            }
        ));
        let other: Incoming = serde_json::from_str(r#"{"op":"something_new","x":1}"#).unwrap();
        assert!(matches!(other, Incoming::Unknown));
        let login: Incoming =
            serde_json::from_str(r#"{"op":"pending_login","ticket":null}"#).unwrap();
        assert!(matches!(login, Incoming::PendingLogin { ticket: None }));
    }

    #[test]
    fn writes_messages() {
        let init = serde_json::to_string(&Outgoing::Init {
            encoded_public_key: "k",
        })
        .unwrap();
        assert_eq!(init, r#"{"op":"init","encoded_public_key":"k"}"#);
        assert_eq!(
            serde_json::to_string(&Outgoing::Heartbeat).unwrap(),
            r#"{"op":"heartbeat"}"#
        );
    }

    #[test]
    fn reads_the_user_record() {
        assert_eq!(
            parse_user_record("123:0:abc_def:alice").as_deref(),
            Some("alice")
        );
        assert_eq!(
            parse_user_record("123:42:0:bob:with:colons").as_deref(),
            Some("bob:with:colons#0042")
        );
        assert_eq!(parse_user_record("nope"), None);
        assert_eq!(parse_user_record("x:1:0:name"), None);
    }
}

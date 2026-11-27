//! Gateway opcodes, including the user-client-only ones observed in the web client.

use serde::{Deserialize, Serialize};

macro_rules! opcodes {
    ($($name:ident = $value:literal),* $(,)?) => {
        /// A gateway opcode. Unknown values are preserved.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(from = "u8", into = "u8")]
        pub enum Opcode {
            $($name,)*
            Unknown(u8),
        }

        impl From<u8> for Opcode {
            fn from(v: u8) -> Self {
                match v {
                    $($value => Self::$name,)*
                    other => Self::Unknown(other),
                }
            }
        }

        impl From<Opcode> for u8 {
            fn from(op: Opcode) -> u8 {
                match op {
                    $(Opcode::$name => $value,)*
                    Opcode::Unknown(other) => other,
                }
            }
        }
    };
}

opcodes! {
    Dispatch = 0,
    Heartbeat = 1,
    Identify = 2,
    PresenceUpdate = 3,
    VoiceStateUpdate = 4,
    VoiceServerPing = 5,
    Resume = 6,
    Reconnect = 7,
    RequestGuildMembers = 8,
    InvalidSession = 9,
    Hello = 10,
    HeartbeatAck = 11,
    CallConnect = 13,
    GuildSubscriptions = 14,
    StreamCreate = 18,
    StreamDelete = 19,
    StreamWatch = 20,
    StreamPing = 21,
    StreamSetPaused = 22,
    RequestGuildApplicationCommands = 24,
    RequestForumUnreads = 28,
    RemoteCommand = 29,
    GetDeletedEntityIdsNotMatchingHash = 30,
    RequestSoundboardSounds = 31,
    RequestLastMessages = 34,
    SearchRecentMembers = 35,
    GuildSubscriptionsBulk = 37,
    GuildChannelsResync = 38,
    RequestChannelMemberCount = 39,
    QosHeartbeat = 40,
    UpdateTimeSpentSessionId = 41,
    RequestChannelInfo = 43,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_known_and_unknown() {
        assert_eq!(Opcode::from(37), Opcode::GuildSubscriptionsBulk);
        assert_eq!(u8::from(Opcode::Hello), 10);
        assert_eq!(Opcode::from(200), Opcode::Unknown(200));
        assert_eq!(serde_json::to_string(&Opcode::Identify).unwrap(), "2");
    }
}

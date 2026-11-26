//! What to do when the gateway closes the connection.

/// Reaction to a close (or a lost connection).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAction {
    /// Reconnect and RESUME the current session.
    Resume,
    /// Reconnect with a fresh IDENTIFY (the session is gone).
    Reidentify,
    /// Do not reconnect: retrying cannot succeed.
    Fatal,
}

pub const UNKNOWN_ERROR: u16 = 4000;
pub const UNKNOWN_OPCODE: u16 = 4001;
pub const DECODE_ERROR: u16 = 4002;
pub const NOT_AUTHENTICATED: u16 = 4003;
pub const AUTHENTICATION_FAILED: u16 = 4004;
pub const ALREADY_AUTHENTICATED: u16 = 4005;
pub const INVALID_SEQ: u16 = 4007;
pub const RATE_LIMITED: u16 = 4008;
pub const SESSION_TIMED_OUT: u16 = 4009;
pub const INVALID_SHARD: u16 = 4010;
pub const SHARDING_REQUIRED: u16 = 4011;
pub const INVALID_API_VERSION: u16 = 4012;
pub const INVALID_INTENTS: u16 = 4013;
pub const DISALLOWED_INTENTS: u16 = 4014;

/// Close code the client uses when it drops a connection but wants to resume.
///
/// Closing with 1000/1001 would invalidate the session server-side.
pub const CLIENT_RECONNECT: u16 = UNKNOWN_ERROR;

/// Close code the client uses to end the session for good.
pub const CLIENT_SHUTDOWN: u16 = 1000;

/// Maps a close code received from the server to an action.
pub fn action(code: u16) -> CloseAction {
    match code {
        AUTHENTICATION_FAILED
        | INVALID_SHARD
        | SHARDING_REQUIRED
        | INVALID_API_VERSION
        | INVALID_INTENTS
        | DISALLOWED_INTENTS => CloseAction::Fatal,
        INVALID_SEQ | SESSION_TIMED_OUT => CloseAction::Reidentify,
        _ => CloseAction::Resume,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_codes() {
        assert_eq!(action(AUTHENTICATION_FAILED), CloseAction::Fatal);
        assert_eq!(action(SESSION_TIMED_OUT), CloseAction::Reidentify);
        assert_eq!(action(INVALID_SEQ), CloseAction::Reidentify);
        assert_eq!(action(RATE_LIMITED), CloseAction::Resume);
        assert_eq!(action(1006), CloseAction::Resume);
    }
}

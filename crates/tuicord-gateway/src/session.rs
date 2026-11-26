//! Session bookkeeping and the IDENTIFY-vs-RESUME decision.

/// What to send after HELLO.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handshake {
    Identify,
    Resume { session_id: String, seq: u64 },
}

#[derive(Debug, Clone, Default)]
pub struct SessionState {
    session_id: Option<String>,
    resume_url: Option<String>,
    seq: Option<u64>,
}

impl SessionState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Tracks the sequence number of every dispatch.
    pub fn on_sequence(&mut self, seq: u64) {
        self.seq = Some(self.seq.map_or(seq, |cur| cur.max(seq)));
    }

    pub fn on_ready(&mut self, session_id: String, resume_url: Option<String>) {
        self.session_id = Some(session_id);
        self.resume_url = resume_url;
    }

    /// Forgets the session (non-resumable INVALID_SESSION or close code).
    pub fn invalidate(&mut self) {
        *self = Self::default();
    }

    pub fn seq(&self) -> Option<u64> {
        self.seq
    }

    /// Host to reconnect to: the resume URL when resuming is possible.
    pub fn resume_url(&self) -> Option<&str> {
        match self.next_handshake() {
            Handshake::Resume { .. } => self.resume_url.as_deref(),
            Handshake::Identify => None,
        }
    }

    pub fn next_handshake(&self) -> Handshake {
        match (&self.session_id, self.seq) {
            (Some(session_id), Some(seq)) => Handshake::Resume {
                session_id: session_id.clone(),
                seq,
            },
            _ => Handshake::Identify,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_without_a_session() {
        assert_eq!(SessionState::new().next_handshake(), Handshake::Identify);
    }

    #[test]
    fn resumes_with_latest_seq() {
        let mut s = SessionState::new();
        s.on_sequence(1);
        s.on_ready("abc".into(), Some("wss://resume".into()));
        s.on_sequence(5);
        s.on_sequence(3); // out of order: keep the max
        assert_eq!(
            s.next_handshake(),
            Handshake::Resume {
                session_id: "abc".into(),
                seq: 5
            }
        );
        assert_eq!(s.resume_url(), Some("wss://resume"));
    }

    #[test]
    fn invalidation_forces_identify() {
        let mut s = SessionState::new();
        s.on_sequence(1);
        s.on_ready("abc".into(), Some("wss://resume".into()));
        s.invalidate();
        assert_eq!(s.next_handshake(), Handshake::Identify);
        assert_eq!(s.resume_url(), None);
    }
}

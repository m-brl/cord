//! Heartbeat scheduling and zombie-connection detection. Pure: time is passed in.

use std::time::Duration;

use tokio::time::Instant;

/// The server did not acknowledge the previous heartbeat: the connection is dead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Zombie;

#[derive(Debug, Clone)]
pub struct Heartbeater {
    interval: Duration,
    next_beat: Instant,
    awaiting_ack: bool,
    last_sent: Option<Instant>,
    latency: Option<Duration>,
}

impl Heartbeater {
    /// `jitter` in `[0, 1)` delays the first beat by `interval * jitter`, as Discord asks.
    pub fn new(interval: Duration, now: Instant, jitter: f64) -> Self {
        Self {
            interval,
            next_beat: now + interval.mul_f64(jitter.clamp(0.0, 1.0)),
            awaiting_ack: false,
            last_sent: None,
            latency: None,
        }
    }

    pub fn interval(&self) -> Duration {
        self.interval
    }

    /// When the next heartbeat is due.
    pub fn next_beat(&self) -> Instant {
        self.next_beat
    }

    /// Records a scheduled beat. Fails if the previous one was never acknowledged.
    pub fn on_scheduled_beat(&mut self, now: Instant) -> Result<(), Zombie> {
        if self.awaiting_ack {
            return Err(Zombie);
        }
        self.record_send(now);
        Ok(())
    }

    /// Records a beat requested by the server (op 1). Never counts as a missed ACK.
    pub fn on_requested_beat(&mut self, now: Instant) {
        self.record_send(now);
    }

    fn record_send(&mut self, now: Instant) {
        self.awaiting_ack = true;
        self.last_sent = Some(now);
        self.next_beat = now + self.interval;
    }

    pub fn on_ack(&mut self, now: Instant) {
        self.awaiting_ack = false;
        self.latency = self.last_sent.map(|sent| now - sent);
    }

    /// Round-trip time of the last acknowledged heartbeat.
    pub fn latency(&self) -> Option<Duration> {
        self.latency
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTERVAL: Duration = Duration::from_secs(40);

    #[test]
    fn first_beat_is_jittered() {
        let now = Instant::now();
        let hb = Heartbeater::new(INTERVAL, now, 0.25);
        assert_eq!(hb.next_beat(), now + Duration::from_secs(10));
    }

    #[test]
    fn acked_beats_keep_going() {
        let t0 = Instant::now();
        let mut hb = Heartbeater::new(INTERVAL, t0, 0.0);
        hb.on_scheduled_beat(t0).unwrap();
        hb.on_ack(t0 + Duration::from_millis(80));
        assert_eq!(hb.latency(), Some(Duration::from_millis(80)));
        assert!(hb.on_scheduled_beat(t0 + INTERVAL).is_ok());
        assert_eq!(hb.next_beat(), t0 + INTERVAL * 2);
    }

    #[test]
    fn missing_ack_is_a_zombie() {
        let t0 = Instant::now();
        let mut hb = Heartbeater::new(INTERVAL, t0, 0.0);
        hb.on_scheduled_beat(t0).unwrap();
        assert_eq!(hb.on_scheduled_beat(t0 + INTERVAL), Err(Zombie));
    }
}

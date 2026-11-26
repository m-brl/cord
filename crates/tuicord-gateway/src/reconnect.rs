//! Reconnection backoff. Pure: randomness is passed in.

use std::time::Duration;

/// Capped exponential backoff with full jitter.
#[derive(Debug, Clone)]
pub struct ReconnectPolicy {
    base: Duration,
    max: Duration,
    attempt: u32,
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self::new(Duration::from_secs(1), Duration::from_secs(60))
    }
}

impl ReconnectPolicy {
    pub fn new(base: Duration, max: Duration) -> Self {
        Self {
            base,
            max,
            attempt: 0,
        }
    }

    /// Delay before the next attempt. `random` in `[0, 1)`.
    ///
    /// The first attempt after a healthy session is immediate-ish (`< base`).
    pub fn next_delay(&mut self, random: f64) -> Duration {
        let ceiling = self
            .base
            .saturating_mul(2u32.saturating_pow(self.attempt))
            .min(self.max);
        self.attempt = self.attempt.saturating_add(1);
        ceiling.mul_f64(random.clamp(0.0, 1.0))
    }

    pub fn attempt(&self) -> u32 {
        self.attempt
    }

    /// Call once a session is established (READY or RESUMED).
    pub fn reset(&mut self) {
        self.attempt = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grows_then_caps() {
        let mut p = ReconnectPolicy::new(Duration::from_secs(1), Duration::from_secs(10));
        let delays: Vec<_> = (0..6).map(|_| p.next_delay(1.0).as_secs()).collect();
        assert_eq!(delays, [1, 2, 4, 8, 10, 10]);
    }

    #[test]
    fn jitter_scales_delay_and_reset_restarts() {
        let mut p = ReconnectPolicy::new(Duration::from_secs(4), Duration::from_secs(60));
        assert_eq!(p.next_delay(0.5), Duration::from_secs(2));
        p.next_delay(0.5);
        p.reset();
        assert_eq!(p.attempt(), 0);
        assert_eq!(p.next_delay(0.0), Duration::ZERO);
    }
}

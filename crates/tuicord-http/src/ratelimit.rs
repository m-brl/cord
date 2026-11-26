//! Rate-limit bookkeeping. Pure: time is passed in, waiting is the caller's job.

use std::collections::HashMap;
use std::time::Duration;

use tokio::time::Instant;

/// The `X-RateLimit-*` headers of a response.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RateLimitHeaders {
    pub limit: Option<u32>,
    pub remaining: Option<u32>,
    pub reset_after: Option<Duration>,
    pub bucket: Option<String>,
    pub global: bool,
    /// `Retry-After` (seconds), sent with 429s.
    pub retry_after: Option<Duration>,
}

impl RateLimitHeaders {
    /// Parses from lowercase header names.
    pub fn from_headers(headers: &HashMap<String, String>) -> Self {
        let get = |name: &str| headers.get(name).map(String::as_str);
        let secs = |name: &str| {
            get(name)
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|s| s.is_finite() && *s >= 0.0)
                .map(Duration::from_secs_f64)
        };
        Self {
            limit: get("x-ratelimit-limit").and_then(|v| v.parse().ok()),
            remaining: get("x-ratelimit-remaining").and_then(|v| v.parse().ok()),
            reset_after: secs("x-ratelimit-reset-after"),
            bucket: get("x-ratelimit-bucket").map(str::to_owned),
            global: get("x-ratelimit-global").is_some_and(|v| v.eq_ignore_ascii_case("true")),
            retry_after: secs("retry-after"),
        }
    }
}

#[derive(Debug, Clone)]
struct Bucket {
    remaining: u32,
    reset_at: Instant,
}

/// Tracks per-route buckets and the global limit.
#[derive(Debug, Default)]
pub struct RateLimiter {
    buckets: HashMap<String, Bucket>,
    global_until: Option<Instant>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes a slot for `key`. Returns how long to wait instead when none is free.
    pub fn try_acquire(&mut self, key: &str, now: Instant) -> Option<Duration> {
        if let Some(until) = self.global_until {
            if until > now {
                return Some(until - now);
            }
            self.global_until = None;
        }
        let bucket = self.buckets.get_mut(key)?;
        if bucket.reset_at <= now {
            // Window elapsed: the next response will tell us the new state.
            self.buckets.remove(key);
            return None;
        }
        if bucket.remaining == 0 {
            return Some(bucket.reset_at - now);
        }
        bucket.remaining -= 1;
        None
    }

    /// Records the bucket state the server reported.
    pub fn update(&mut self, key: &str, headers: &RateLimitHeaders, now: Instant) {
        if let (Some(remaining), Some(reset_after)) = (headers.remaining, headers.reset_after) {
            self.buckets.insert(
                key.to_owned(),
                Bucket {
                    remaining,
                    reset_at: now + reset_after,
                },
            );
        }
    }

    /// Records a 429.
    pub fn on_rate_limited(
        &mut self,
        key: &str,
        retry_after: Duration,
        global: bool,
        now: Instant,
    ) {
        let until = now + retry_after;
        if global {
            self.global_until = Some(self.global_until.map_or(until, |g| g.max(until)));
        } else {
            self.buckets.insert(
                key.to_owned(),
                Bucket {
                    remaining: 0,
                    reset_at: until,
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(remaining: u32, reset_after_secs: f64) -> RateLimitHeaders {
        RateLimitHeaders {
            remaining: Some(remaining),
            reset_after: Some(Duration::from_secs_f64(reset_after_secs)),
            ..Default::default()
        }
    }

    #[test]
    fn unknown_bucket_is_free() {
        assert_eq!(RateLimiter::new().try_acquire("k", Instant::now()), None);
    }

    #[test]
    fn exhausted_bucket_waits_until_reset() {
        let t0 = Instant::now();
        let mut rl = RateLimiter::new();
        rl.update("k", &headers(1, 2.0), t0);
        assert_eq!(rl.try_acquire("k", t0), None);
        assert_eq!(rl.try_acquire("k", t0), Some(Duration::from_secs(2)));
        assert_eq!(rl.try_acquire("other", t0), None);
        assert_eq!(rl.try_acquire("k", t0 + Duration::from_secs(2)), None);
    }

    #[test]
    fn global_limit_blocks_every_route() {
        let t0 = Instant::now();
        let mut rl = RateLimiter::new();
        rl.on_rate_limited("k", Duration::from_secs(3), true, t0);
        assert_eq!(rl.try_acquire("anything", t0), Some(Duration::from_secs(3)));
        assert_eq!(
            rl.try_acquire("anything", t0 + Duration::from_secs(3)),
            None
        );
    }

    #[test]
    fn route_429_blocks_only_that_route() {
        let t0 = Instant::now();
        let mut rl = RateLimiter::new();
        rl.on_rate_limited("k", Duration::from_millis(500), false, t0);
        assert_eq!(rl.try_acquire("k", t0), Some(Duration::from_millis(500)));
        assert_eq!(rl.try_acquire("j", t0), None);
    }

    #[test]
    fn parses_headers() {
        let map: HashMap<String, String> = [
            ("x-ratelimit-remaining", "4"),
            ("x-ratelimit-reset-after", "1.5"),
            ("x-ratelimit-bucket", "abc"),
            ("x-ratelimit-global", "true"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let h = RateLimitHeaders::from_headers(&map);
        assert_eq!(h.remaining, Some(4));
        assert_eq!(h.reset_after, Some(Duration::from_millis(1500)));
        assert_eq!(h.bucket.as_deref(), Some("abc"));
        assert!(h.global);
    }
}

//! Payload and rate limits.

use std::collections::HashMap;
use std::time::Instant;

pub const MAX_PAYLOAD_BYTES: usize = 1024 * 1024;
pub const RATE_LIMIT_PER_SEC: f64 = 20.0;
pub const RATE_LIMIT_BURST: f64 = 40.0;

#[derive(Debug, Clone)]
struct Bucket {
    tokens: f64,
    last: Instant,
}

impl Bucket {
    fn new(now: Instant) -> Self {
        Self {
            tokens: RATE_LIMIT_BURST,
            last: now,
        }
    }

    fn allow(&mut self, now: Instant) -> bool {
        let elapsed = now.duration_since(self.last).as_secs_f64();
        if elapsed > 0.0 {
            self.tokens = (self.tokens + elapsed * RATE_LIMIT_PER_SEC).min(RATE_LIMIT_BURST);
            self.last = now;
        }
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// Per-token rate limiter. Keys should be opaque token identifiers.
#[derive(Debug, Default)]
pub struct RateLimiter {
    buckets: HashMap<String, Bucket>,
}

impl RateLimiter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if the request is allowed.
    pub fn check(&mut self, token_key: &str, now: Instant) -> bool {
        let bucket = self
            .buckets
            .entry(token_key.to_owned())
            .or_insert_with(|| Bucket::new(now));
        bucket.allow(now)
    }
}

#[must_use]
pub fn payload_too_large(content_length: Option<u64>, body_len: usize) -> bool {
    if let Some(len) = content_length {
        if len as usize > MAX_PAYLOAD_BYTES {
            return true;
        }
    }
    body_len > MAX_PAYLOAD_BYTES
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn allows_burst_then_limits() {
        let mut rl = RateLimiter::new();
        let now = Instant::now();
        for _ in 0..40 {
            assert!(rl.check("t1", now));
        }
        assert!(!rl.check("t1", now));
    }

    #[test]
    fn refills_over_time() {
        let mut rl = RateLimiter::new();
        let now = Instant::now();
        for _ in 0..40 {
            assert!(rl.check("t1", now));
        }
        assert!(!rl.check("t1", now));
        let later = now + Duration::from_millis(100); // +2 tokens at 20/s
        assert!(rl.check("t1", later));
        assert!(rl.check("t1", later));
        assert!(!rl.check("t1", later));
    }

    #[test]
    fn separate_tokens_have_separate_buckets() {
        let mut rl = RateLimiter::new();
        let now = Instant::now();
        for _ in 0..40 {
            assert!(rl.check("a", now));
        }
        assert!(!rl.check("a", now));
        assert!(rl.check("b", now));
    }

    #[test]
    fn payload_limit_checks() {
        assert!(!payload_too_large(Some(100), 100));
        assert!(payload_too_large(Some(1024 * 1024 + 1), 0));
        assert!(payload_too_large(None, 1024 * 1024 + 1));
    }
}

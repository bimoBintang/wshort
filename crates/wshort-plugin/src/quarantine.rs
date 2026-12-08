//! Strike/quarantine policy (WS-1107).
//!
//! A plugin that misbehaves repeatedly is quarantined: 3 strikes within 10
//! minutes moves it to `Disabled`. This module is pure state; the runtime
//! owns timers, I/O, and notifications.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// Default policy: 3 strikes in 10 minutes.
pub const DEFAULT_STRIKE_LIMIT: usize = 3;
pub const DEFAULT_STRIKE_WINDOW: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StrikeOutcome {
    pub strikes_in_window: usize,
    pub quarantined: bool,
}

/// Per-plugin strike window.
#[derive(Debug, Clone)]
pub struct StrikeTracker {
    limit: usize,
    window: Duration,
    strikes: VecDeque<Instant>,
    quarantined: bool,
}

impl StrikeTracker {
    #[must_use]
    pub fn new(limit: usize, window: Duration) -> Self {
        Self {
            limit: limit.max(1),
            window,
            strikes: VecDeque::new(),
            quarantined: false,
        }
    }

    #[must_use]
    pub fn with_defaults() -> Self {
        Self::new(DEFAULT_STRIKE_LIMIT, DEFAULT_STRIKE_WINDOW)
    }

    #[must_use]
    pub fn is_quarantined(&self) -> bool {
        self.quarantined
    }

    #[must_use]
    pub fn strikes_in_window(&self, now: Instant) -> usize {
        self.count_after_prune(now)
    }

    /// Record a plugin fault. Returns the current window count and whether the
    /// plugin crossed the quarantine threshold.
    pub fn record(&mut self, now: Instant) -> StrikeOutcome {
        self.prune(now);
        if self.quarantined {
            return StrikeOutcome {
                strikes_in_window: self.strikes.len(),
                quarantined: true,
            };
        }
        self.strikes.push_back(now);
        let strikes_in_window = self.strikes.len();
        if strikes_in_window >= self.limit {
            self.quarantined = true;
        }
        StrikeOutcome {
            strikes_in_window,
            quarantined: self.quarantined,
        }
    }

    /// Clear quarantine and strike history (explicit admin/user action).
    pub fn clear(&mut self) {
        self.strikes.clear();
        self.quarantined = false;
    }

    fn count_after_prune(&self, now: Instant) -> usize {
        self.strikes
            .iter()
            .filter(|instant| now.duration_since(**instant) <= self.window)
            .count()
    }

    fn prune(&mut self, now: Instant) {
        while let Some(front) = self.strikes.front() {
            if now.duration_since(*front) > self.window {
                self.strikes.pop_front();
            } else {
                break;
            }
        }
    }
}

/// Host-owned strike policy for all plugins.
#[derive(Debug, Default)]
pub struct StrikePolicy {
    trackers: HashMap<String, StrikeTracker>,
    limit: usize,
    window: Duration,
}

impl StrikePolicy {
    #[must_use]
    pub fn new(limit: usize, window: Duration) -> Self {
        Self {
            trackers: HashMap::new(),
            limit: limit.max(1),
            window,
        }
    }

    #[must_use]
    pub fn with_defaults() -> Self {
        Self::new(DEFAULT_STRIKE_LIMIT, DEFAULT_STRIKE_WINDOW)
    }

    pub fn record(&mut self, plugin_id: &str, now: Instant) -> StrikeOutcome {
        let tracker = self
            .trackers
            .entry(plugin_id.to_owned())
            .or_insert_with(|| StrikeTracker::new(self.limit, self.window));
        tracker.record(now)
    }

    #[must_use]
    pub fn is_quarantined(&self, plugin_id: &str) -> bool {
        self.trackers
            .get(plugin_id)
            .is_some_and(StrikeTracker::is_quarantined)
    }

    pub fn clear(&mut self, plugin_id: &str) {
        if let Some(tracker) = self.trackers.get_mut(plugin_id) {
            tracker.clear();
        }
    }

    #[must_use]
    pub fn strikes_in_window(&self, plugin_id: &str, now: Instant) -> usize {
        self.trackers
            .get(plugin_id)
            .map_or(0, |tracker| tracker.strikes_in_window(now))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn third_strike_in_window_quarantines() {
        let base = Instant::now();
        let mut tracker = StrikeTracker::new(3, Duration::from_secs(600));
        assert!(!tracker.record(base).quarantined);
        assert!(!tracker.record(base + Duration::from_secs(1)).quarantined);
        let out = tracker.record(base + Duration::from_secs(2));
        assert!(out.quarantined);
        assert_eq!(out.strikes_in_window, 3);
        assert!(tracker.is_quarantined());
    }

    #[test]
    fn strikes_outside_window_do_not_quarantine() {
        let base = Instant::now();
        let mut tracker = StrikeTracker::new(3, Duration::from_secs(10));
        assert!(!tracker.record(base).quarantined);
        assert!(!tracker.record(base + Duration::from_secs(11)).quarantined);
        assert!(!tracker.record(base + Duration::from_secs(12)).quarantined);
        assert!(!tracker.is_quarantined());
        assert_eq!(tracker.strikes_in_window(base + Duration::from_secs(12)), 2);
    }

    #[test]
    fn clear_resets_quarantine() {
        let base = Instant::now();
        let mut policy = StrikePolicy::new(2, Duration::from_secs(60));
        assert!(!policy.record("@a/b", base).quarantined);
        assert!(
            policy
                .record("@a/b", base + Duration::from_secs(1))
                .quarantined
        );
        assert!(policy.is_quarantined("@a/b"));
        policy.clear("@a/b");
        assert!(!policy.is_quarantined("@a/b"));
        assert_eq!(
            policy.strikes_in_window("@a/b", base + Duration::from_secs(2)),
            0
        );
    }
}

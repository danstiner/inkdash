//! When to try again after failures, for work done lazily by whoever needs its result.

use std::time::{Duration, Instant};

use crate::backoff;

/// The schedule of attempts at something that failed: none before the wait `backoff` gives for
/// the failures so far has passed.
#[derive(Debug, Clone, Copy)]
pub struct Retry {
    failures: u32,
    not_before: Instant,
}

impl Retry {
    /// A schedule with no failures yet, so an attempt may be made at `now`.
    pub fn new(now: Instant) -> Retry {
        Retry {
            failures: 0,
            not_before: now,
        }
    }

    /// Records another failure at `now` and returns the wait before the next attempt.
    pub fn failed(&mut self, now: Instant) -> Duration {
        self.failures = self.failures.saturating_add(1);
        let wait = backoff(self.failures);
        self.not_before = now + wait;
        wait
    }

    /// Whether an attempt may be made at `now`.
    pub fn ready(&self, now: Instant) -> bool {
        now >= self.not_before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn no_attempt_before_the_wait_has_passed() {
        let t = Instant::now();
        let mut retry = Retry::new(t);
        assert!(retry.ready(t));
        assert_eq!(retry.failed(t), s(1));
        assert!(!retry.ready(t));
        assert!(!retry.ready(t + Duration::from_millis(999)));
        assert!(retry.ready(t + s(1)));
    }

    #[test]
    fn each_failure_waits_longer_up_to_a_minute() {
        let t = Instant::now();
        let mut retry = Retry::new(t);
        assert_eq!(retry.failed(t), s(1));
        assert_eq!(retry.failed(t), s(2));
        assert_eq!(retry.failed(t), s(4));
        for _ in 0..20 {
            retry.failed(t);
        }
        assert_eq!(retry.failed(t), s(60));
        assert!(!retry.ready(t + s(59)));
        assert!(retry.ready(t + s(60)));
    }
}

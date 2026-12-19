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
    /// A first failure at `now`. Returns the schedule and how long it waits.
    pub fn first_failure(now: Instant) -> (Retry, Duration) {
        let mut retry = Retry {
            failures: 0,
            not_before: now,
        };
        let wait = retry.failed(now);
        (retry, wait)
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

    /// The failures so far.
    pub fn failures(&self) -> u32 {
        self.failures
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
        let (retry, wait) = Retry::first_failure(t);
        assert_eq!(wait, s(1));
        assert!(!retry.ready(t));
        assert!(!retry.ready(t + Duration::from_millis(999)));
        assert!(retry.ready(t + s(1)));
    }

    #[test]
    fn each_failure_waits_longer_up_to_a_minute() {
        let t = Instant::now();
        let (mut retry, _) = Retry::first_failure(t);
        assert_eq!(retry.failed(t), s(2));
        assert_eq!(retry.failed(t), s(4));
        for _ in 0..20 {
            retry.failed(t);
        }
        assert_eq!(retry.failed(t), s(60));
        assert!(!retry.ready(t + s(59)));
        assert!(retry.ready(t + s(60)));
        assert_eq!(retry.failures(), 24);
    }
}

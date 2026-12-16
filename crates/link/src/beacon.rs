//! The reference clock's time as the link hands it out: a time, and the instant it was received.
//!
//! This module reads no clock and sets none. The caller carries the time to the instant it
//! sets its own clock.

use std::time::Instant;

use protocol::UtcMillis;

/// A time from the reference clock, and the instant it was received.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeBeacon {
    /// The time the reference clock sent.
    pub remote_time: UtcMillis,
    /// When it was received.
    pub received: Instant,
}

impl TimeBeacon {
    /// The reference clock's time at `now`: the time it sent, carried on by the time since it
    /// was received.
    pub fn at(&self, now: Instant) -> UtcMillis {
        let passed = now.saturating_duration_since(self.received).as_millis();
        UtcMillis(
            self.remote_time
                .0
                .saturating_add(i64::try_from(passed).unwrap_or(i64::MAX)),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn beacon(remote: i64, received: Instant) -> TimeBeacon {
        TimeBeacon {
            remote_time: UtcMillis(remote),
            received,
        }
    }

    #[test]
    fn a_beacon_is_carried_from_its_receipt_to_now() {
        let t = Instant::now();
        assert_eq!(beacon(10_000, t).at(t), UtcMillis(10_000));
        assert_eq!(beacon(10_000, t).at(t + ms(250)), UtcMillis(10_250));
    }

    #[test]
    fn a_beacon_from_the_future_is_carried_by_nothing() {
        let t = Instant::now();
        assert_eq!(beacon(1_000, t + ms(5)).at(t), UtcMillis(1_000));
    }

    #[test]
    fn the_extremes_saturate() {
        let t = Instant::now();
        assert_eq!(beacon(i64::MAX, t).at(t + ms(5)), UtcMillis(i64::MAX));
        assert_eq!(beacon(i64::MIN, t).at(t), UtcMillis(i64::MIN));
    }
}

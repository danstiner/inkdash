//! What the reference clock says the local clock should do.
//!
//! The link thread measures each time beacon against the local clock. This module reads no
//! clock and moves none: it says when to step the clock at once and what offset to keep for the
//! next `take`.

use std::fmt;
use std::time::{Duration, Instant};

use protocol::UtcMillis;

/// What the reference clock says the local clock should do. Pure: it reads no clock.
///
/// It holds no allocation and can be made in a `const` context.
#[derive(Debug, Default)]
pub struct TimeSync {
    pending: Option<ClockOffset>,
}

impl TimeSync {
    /// A `TimeSync` with nothing pending.
    pub const fn new() -> TimeSync {
        TimeSync { pending: None }
    }

    /// Measures `beacon` against `local`, the local clock's reading at `now`.
    ///
    /// With the clock unset (`local` is `None`) or the offset over `STEP_THRESHOLD`, it returns
    /// the time to step to now, which is the beacon's time carried to `now`, and drops anything
    /// pending. Otherwise it keeps the offset for `take`, in place of any earlier one, and
    /// returns `None`.
    #[must_use]
    pub fn measure(
        &mut self,
        beacon: TimeBeacon,
        local: Option<UtcMillis>,
        now: Instant,
    ) -> Option<UtcMillis> {
        let reference = beacon.at(now);
        let offset = local.map(|local| ClockOffset {
            ms: reference.0.saturating_sub(local.0),
        });
        match offset {
            Some(offset) if offset.ms.unsigned_abs() <= STEP_THRESHOLD.as_millis() as u64 => {
                self.pending = Some(offset);
                None
            }
            _ => {
                self.pending = None;
                Some(reference)
            }
        }
    }

    /// The pending offset, once.
    pub fn take(&mut self) -> Option<ClockOffset> {
        self.pending.take()
    }
}

/// An offset over this is stepped at once; one of this size or under waits for the next `take`.
pub const STEP_THRESHOLD: Duration = Duration::from_secs(60);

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

/// How far the reference clock is ahead of the local one: negative when the local clock is
/// ahead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockOffset {
    ms: i64,
}

impl ClockOffset {
    /// The local clock's `reading` corrected by this offset, saturating.
    pub fn apply(self, reading: UtcMillis) -> UtcMillis {
        UtcMillis(reading.0.saturating_add(self.ms))
    }
}

/// As `+40 ms` or `-157 ms`.
impl fmt::Display for ClockOffset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:+} ms", self.ms)
    }
}

#[cfg(test)]
mod tests {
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
    fn the_first_time_steps_to_the_beacon_carried_to_now() {
        let (mut sync, t) = (TimeSync::new(), Instant::now());
        assert_eq!(
            sync.measure(beacon(10_000, t), None, t + ms(250)),
            Some(UtcMillis(10_250))
        );
        assert_eq!(sync.take(), None);
    }

    #[test]
    fn exactly_the_threshold_waits_and_one_more_steps_in_both_directions() {
        let t = Instant::now();
        for sign in [1, -1] {
            let mut sync = TimeSync::new();
            let local = Some(UtcMillis(1_000_000));
            let remote = |off: i64| 1_000_000 + sign * off;
            assert_eq!(sync.measure(beacon(remote(60_000), t), local, t), None);
            assert_eq!(
                sync.take().map(|o| o.apply(UtcMillis(0))),
                Some(UtcMillis(sign * 60_000))
            );
            assert_eq!(
                sync.measure(beacon(remote(60_001), t), local, t),
                Some(UtcMillis(remote(60_001)))
            );
            assert_eq!(sync.take(), None);
        }
    }

    #[test]
    fn a_pending_offset_is_taken_once() {
        let (mut sync, t) = (TimeSync::new(), Instant::now());
        assert_eq!(
            sync.measure(beacon(1_040, t), Some(UtcMillis(1_000)), t),
            None
        );
        assert_eq!(sync.take().map(|o| o.to_string()), Some("+40 ms".into()));
        assert_eq!(sync.take(), None);
    }

    #[test]
    fn a_newer_offset_replaces_the_pending_one() {
        let (mut sync, t) = (TimeSync::new(), Instant::now());
        let local = Some(UtcMillis(1_000));
        assert_eq!(sync.measure(beacon(1_040, t), local, t), None);
        assert_eq!(sync.measure(beacon(843, t), local, t), None);
        assert_eq!(sync.take().map(|o| o.to_string()), Some("-157 ms".into()));
        assert_eq!(sync.take(), None);
    }

    #[test]
    fn a_step_drops_what_is_pending() {
        let (mut sync, t) = (TimeSync::new(), Instant::now());
        let local = Some(UtcMillis(1_000_000));
        assert_eq!(sync.measure(beacon(1_000_040, t), local, t), None);
        assert!(sync.measure(beacon(2_000_000, t), local, t).is_some());
        assert_eq!(sync.take(), None);
        assert_eq!(sync.measure(beacon(1_000_040, t), local, t), None);
        assert!(sync.measure(beacon(5, t), None, t).is_some());
        assert_eq!(sync.take(), None);
    }

    #[test]
    fn the_offset_is_measured_at_now_not_at_receipt() {
        let (mut sync, t) = (TimeSync::new(), Instant::now());
        // The beacon says 1 000 and is 500 ms old, so the reference reads 1 500: 40 ms ahead.
        assert_eq!(
            sync.measure(beacon(1_000, t), Some(UtcMillis(1_460)), t + ms(500)),
            None
        );
        assert_eq!(sync.take().map(|o| o.to_string()), Some("+40 ms".into()));
    }

    #[test]
    fn a_beacon_from_the_future_is_carried_by_nothing() {
        let t = Instant::now();
        assert_eq!(beacon(1_000, t + ms(5)).at(t), UtcMillis(1_000));
    }

    #[test]
    fn the_extremes_saturate() {
        let t = Instant::now();
        let mut sync = TimeSync::new();
        assert_eq!(
            sync.measure(beacon(i64::MAX, t), Some(UtcMillis(i64::MIN)), t),
            Some(UtcMillis(i64::MAX))
        );
        assert_eq!(beacon(i64::MAX, t).at(t + ms(5)), UtcMillis(i64::MAX));
        let mut sync = TimeSync::new();
        assert!(
            sync.measure(beacon(i64::MIN, t), Some(UtcMillis(i64::MAX)), t)
                .is_some()
        );
    }

    #[test]
    fn an_offset_shows_its_sign_and_applies_to_a_reading() {
        let (mut sync, t) = (TimeSync::new(), Instant::now());
        let _ = sync.measure(beacon(1_040, t), Some(UtcMillis(1_000)), t);
        let ahead = sync.take().unwrap();
        assert_eq!(ahead.to_string(), "+40 ms");
        assert_eq!(ahead.apply(UtcMillis(5_000)), UtcMillis(5_040));
        assert_eq!(ahead.apply(UtcMillis(i64::MAX)), UtcMillis(i64::MAX));
        let _ = sync.measure(beacon(843, t), Some(UtcMillis(1_000)), t);
        let behind = sync.take().unwrap();
        assert_eq!(behind.to_string(), "-157 ms");
        assert_eq!(behind.apply(UtcMillis(5_000)), UtcMillis(4_843));
        assert_eq!(behind.apply(UtcMillis(i64::MIN)), UtcMillis(i64::MIN));
    }
}

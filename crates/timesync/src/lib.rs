//! The device's clock kept against the add-on's.
//!
//! The link thread measures each time the add-on sends and keeps it as
//! pending. The UI thread applies what is pending when it wakes, so the clock
//! only moves at one point of its cycle.

#![forbid(unsafe_code)]

use std::time::{Duration, Instant};

use protocol::UtcMillis;

/// An offset over this wakes the UI to apply it; one of this size or smaller
/// waits for the UI's next wake.
pub const URGENT: Duration = Duration::from_secs(60);

/// The device's clock against the add-on's: the sample still to apply, and
/// when the last one was heard.
///
/// It holds no allocation and can be made in a `const` context.
#[derive(Debug, Default)]
pub struct ClockSync {
    pending: Option<Sample>,
    last: Option<Instant>,
}

impl ClockSync {
    /// A `ClockSync` with nothing heard yet.
    pub const fn new() -> ClockSync {
        ClockSync {
            pending: None,
            last: None,
        }
    }

    /// Takes a sample, measures the clock's offset from it and keeps it as
    /// pending in place of any earlier one. `now` is the current instant: the
    /// clock is read at the same moment.
    pub fn heard(&mut self, sample: Sample, now: Instant, clock: &impl WallClock) -> Measured {
        let offset_ms = clock
            .now()
            .map(|clock| sample.at(now).0.saturating_sub(clock.0));
        let since_last = self
            .last
            .map(|last| sample.heard.saturating_duration_since(last));
        let unapplied = self.pending.replace(sample).is_some();
        self.last = Some(sample.heard);
        Measured {
            offset_ms,
            since_last,
            unapplied,
            wake: offset_ms
                .is_none_or(|offset| u128::from(offset.unsigned_abs()) > URGENT.as_millis()),
        }
    }

    /// Applies the pending sample, once, and returns the clock as the UI's
    /// cycle reads it. The target is the sample's time carried forward to
    /// `now`, the current instant. Take `now` once this value is locked, so the
    /// pending sample was heard before it; a sample heard after `now` is
    /// applied with no carry.
    pub fn wake(&mut self, clock: &mut impl WallClock, now: Instant) -> Reading {
        let mut stepped = false;
        if let Some(sample) = self.pending.take() {
            let to = sample.at(now);
            if clock.now() != Some(to) {
                stepped = clock.step(to);
            }
        }
        Reading {
            now: clock.now(),
            stepped,
        }
    }
}

/// The add-on's time and the monotonic instant it was heard at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub addon: UtcMillis,
    pub heard: Instant,
}

impl Sample {
    /// The add-on's time at `now`: the time it sent, run on by the monotonic
    /// time since it was heard.
    pub fn at(&self, now: Instant) -> UtcMillis {
        let passed = now.saturating_duration_since(self.heard).as_millis();
        UtcMillis(
            self.addon
                .0
                .saturating_add(i64::try_from(passed).unwrap_or(i64::MAX)),
        )
    }
}

/// What the link thread learns from a sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Measured {
    /// The add-on's time minus the clock's, in milliseconds; `None` when the
    /// clock was never set.
    pub offset_ms: Option<i64>,
    /// The time since the sample before this one was heard; `None` for the
    /// first.
    pub since_last: Option<Duration>,
    /// Whether the sample before this one was still pending, never applied:
    /// then `offset_ms` still holds the offset it measured.
    pub unapplied: bool,
    /// Whether the UI should wake now to apply the sample.
    pub wake: bool,
}

/// What a UI cycle reads after a wake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    /// The clock, after any step; `None` until it was set.
    pub now: Option<UtcMillis>,
    /// Whether this wake moved the clock.
    pub stepped: bool,
}

/// The device's wall clock.
pub trait WallClock {
    /// The time, or `None` until the clock was set.
    fn now(&self) -> Option<UtcMillis>;

    /// Sets the clock to `to`, and says whether it moved: a clock may refuse.
    fn step(&mut self, to: UtcMillis) -> bool;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clock that is set by `step` and stays where it is otherwise.
    #[derive(Default)]
    struct Fake {
        time: Option<UtcMillis>,
        steps: Vec<UtcMillis>,
    }

    impl Fake {
        fn at(ms: i64) -> Fake {
            Fake {
                time: Some(UtcMillis(ms)),
                steps: Vec::new(),
            }
        }
    }

    impl WallClock for Fake {
        fn now(&self) -> Option<UtcMillis> {
            self.time
        }

        fn step(&mut self, to: UtcMillis) -> bool {
            self.time = Some(to);
            self.steps.push(to);
            true
        }
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn sample(addon: i64, heard: Instant) -> Sample {
        Sample {
            addon: UtcMillis(addon),
            heard,
        }
    }

    #[test]
    fn the_first_time_is_applied_and_wakes() {
        let (mut sync, mut clock, t) = (ClockSync::new(), Fake::default(), Instant::now());
        let heard = sync.heard(sample(5_000, t), t, &clock);
        assert_eq!(
            heard,
            Measured {
                offset_ms: None,
                since_last: None,
                unapplied: false,
                wake: true
            }
        );
        let reading = sync.wake(&mut clock, t);
        assert_eq!(
            reading,
            Reading {
                now: Some(UtcMillis(5_000)),
                stepped: true
            }
        );
    }

    #[test]
    fn sixty_seconds_waits_and_more_wakes_in_both_directions() {
        let t = Instant::now();
        for (clock_at, offset, wake) in [
            (100_000, 60_000, false),
            (100_000, 60_001, true),
            (100_000, -60_000, false),
            (100_000, -60_001, true),
            (100_000, 0, false),
        ] {
            let mut sync = ClockSync::new();
            let clock = Fake::at(clock_at);
            let heard = sync.heard(sample(clock_at + offset, t), t, &clock);
            assert_eq!(heard.offset_ms, Some(offset));
            assert_eq!(heard.wake, wake, "offset {offset}");
        }
    }

    #[test]
    fn the_offset_is_measured_at_the_moment_it_is_heard() {
        let (mut sync, t) = (ClockSync::new(), Instant::now());
        let clock = Fake::at(10_000);
        let heard = sync.heard(sample(10_000, t), t + ms(250), &clock);
        assert_eq!(heard.offset_ms, Some(250));
    }

    #[test]
    fn a_pending_sample_is_applied_once_at_the_next_wake() {
        let (mut sync, mut clock, t) = (ClockSync::new(), Fake::at(1_000), Instant::now());
        sync.heard(sample(1_500, t), t, &clock);
        assert!(clock.steps.is_empty());
        assert!(sync.wake(&mut clock, t).stepped);
        assert!(!sync.wake(&mut clock, t + ms(10)).stepped);
        assert_eq!(clock.steps, [UtcMillis(1_500)]);
    }

    #[test]
    fn the_step_is_carried_forward_to_when_it_is_applied() {
        let (mut sync, mut clock, t) = (ClockSync::new(), Fake::at(1_000), Instant::now());
        sync.heard(sample(2_000, t), t, &clock);
        let reading = sync.wake(&mut clock, t + ms(42_000));
        assert_eq!(clock.steps, [UtcMillis(44_000)]);
        assert_eq!(reading.now, Some(UtcMillis(44_000)));
    }

    #[test]
    fn a_newer_sample_replaces_the_pending_one() {
        let (mut sync, mut clock, t) = (ClockSync::new(), Fake::at(1_000), Instant::now());
        sync.heard(sample(1_100, t), t, &clock);
        sync.heard(sample(5_000, t + ms(800)), t + ms(800), &clock);
        sync.wake(&mut clock, t + ms(1_000));
        // Keeping the first sample would have stepped to 2 100.
        assert_eq!(clock.steps, [UtcMillis(5_200)]);
    }

    #[test]
    fn a_sample_says_how_long_since_the_last_and_whether_that_one_was_applied() {
        let (mut sync, mut clock, t) = (ClockSync::new(), Fake::at(1_000), Instant::now());
        let first = sync.heard(sample(1_040, t), t, &clock);
        assert_eq!((first.since_last, first.unapplied), (None, false));
        let second = sync.heard(sample(21_040, t + ms(20_000)), t + ms(20_000), &clock);
        assert_eq!(
            (second.since_last, second.unapplied),
            (Some(ms(20_000)), true)
        );
        sync.wake(&mut clock, t + ms(20_000));
        let third = sync.heard(sample(81_040, t + ms(80_000)), t + ms(80_000), &clock);
        assert_eq!(
            (third.since_last, third.unapplied),
            (Some(ms(60_000)), false)
        );
    }

    #[test]
    fn a_step_the_clock_refuses_is_not_stepped() {
        struct Refusing(UtcMillis);
        impl WallClock for Refusing {
            fn now(&self) -> Option<UtcMillis> {
                Some(self.0)
            }
            fn step(&mut self, _: UtcMillis) -> bool {
                false
            }
        }
        let (mut sync, mut clock, t) =
            (ClockSync::new(), Refusing(UtcMillis(1_000)), Instant::now());
        sync.heard(sample(90_000, t), t, &clock);
        let reading = sync.wake(&mut clock, t);
        assert_eq!(
            reading,
            Reading {
                now: Some(UtcMillis(1_000)),
                stepped: false
            }
        );
    }

    #[test]
    fn a_sample_that_agrees_with_the_clock_does_not_step() {
        let (mut sync, mut clock, t) = (ClockSync::new(), Fake::at(5_000), Instant::now());
        sync.heard(sample(5_000, t), t, &clock);
        let reading = sync.wake(&mut clock, t);
        assert!(!reading.stepped);
        assert!(clock.steps.is_empty());
        assert_eq!(reading.now, Some(UtcMillis(5_000)));
    }

    #[test]
    fn a_wake_with_nothing_pending_does_not_step() {
        let (mut sync, mut clock, t) = (ClockSync::new(), Fake::at(7_000), Instant::now());
        let reading = sync.wake(&mut clock, t);
        assert_eq!(
            reading,
            Reading {
                now: Some(UtcMillis(7_000)),
                stepped: false
            }
        );
        assert!(clock.steps.is_empty());

        let mut unset = Fake::default();
        assert_eq!(
            sync.wake(&mut unset, t),
            Reading {
                now: None,
                stepped: false
            }
        );
    }

    #[test]
    fn the_reading_is_the_stepped_clock() {
        let (mut sync, mut clock, t) = (ClockSync::new(), Fake::at(1_000), Instant::now());
        sync.heard(sample(900_000, t), t, &clock);
        assert_eq!(sync.wake(&mut clock, t).now, clock.now());
        assert_eq!(clock.now(), Some(UtcMillis(900_000)));
    }

    #[test]
    fn an_older_addon_time_is_applied() {
        let (mut sync, mut clock, t) = (ClockSync::new(), Fake::at(100_000), Instant::now());
        sync.heard(sample(200_000, t), t, &clock);
        sync.wake(&mut clock, t);
        // The add-on's clock was set back: 90 s earlier than the last time.
        let heard = sync.heard(sample(110_000, t + ms(10)), t + ms(10), &clock);
        assert_eq!(heard.offset_ms, Some(-90_000));
        assert!(heard.wake);
        let reading = sync.wake(&mut clock, t + ms(20));
        assert_eq!(reading.now, Some(UtcMillis(110_010)));
        assert_eq!(clock.steps.len(), 2);
    }

    #[test]
    fn a_clock_sync_can_be_made_in_a_static() {
        static SYNC: std::sync::Mutex<ClockSync> = std::sync::Mutex::new(ClockSync::new());
        assert!(SYNC.lock().unwrap().pending.is_none());
    }
}

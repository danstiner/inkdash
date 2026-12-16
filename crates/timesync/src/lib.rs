//! The device's clock kept against the add-on's.
//!
//! The link thread measures each time the add-on sends and keeps it as
//! pending. The UI thread applies what is pending when it wakes, so the clock
//! only moves at one point of its cycle.

#![forbid(unsafe_code)]

use std::time::{Duration, Instant};

use protocol::UtcMillis;

/// An offset over this wakes the UI to apply it; a smaller one waits for the
/// UI's next wake.
pub const URGENT: Duration = Duration::from_secs(60);

/// The device's clock against the add-on's: the sample still to apply.
///
/// It holds no allocation and can be made in a `const` context.
#[derive(Debug, Default)]
pub struct ClockSync {
    pending: Option<Sample>,
}

impl ClockSync {
    /// A clock with nothing pending.
    pub const fn new() -> ClockSync {
        ClockSync { pending: None }
    }

    /// Takes a sample, measures the clock's offset from it and keeps it as
    /// pending in place of any earlier one. `now` is the current instant: the
    /// clock is read at the same moment.
    pub fn heard(&mut self, sample: Sample, now: Instant, clock: &impl Clock) -> Heard {
        let offset_ms = clock
            .now()
            .map(|clock| sample.at(now).0.saturating_sub(clock.0));
        self.pending = Some(sample);
        Heard {
            offset_ms,
            wake: offset_ms
                .is_none_or(|offset| u128::from(offset.unsigned_abs()) > URGENT.as_millis()),
        }
    }

    /// Applies the pending sample, once, and returns the clock as the UI's
    /// cycle reads it. The target is the sample's time carried forward to
    /// `now`, the current instant, taken once the caller holds this value (so
    /// no sample heard later can be older than it).
    pub fn wake(&mut self, clock: &mut impl Clock, now: Instant) -> Reading {
        let mut stepped = false;
        if let Some(sample) = self.pending.take() {
            let to = sample.at(now);
            if clock.now() != Some(to) {
                clock.step(to);
                stepped = true;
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
pub struct Heard {
    /// The add-on's time minus the clock's, in milliseconds; `None` when the
    /// clock was never set.
    pub offset_ms: Option<i64>,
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
pub trait Clock {
    /// The time, or `None` until the clock was set.
    fn now(&self) -> Option<UtcMillis>;

    /// Sets the clock to `to`.
    fn step(&mut self, to: UtcMillis);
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

    impl Clock for Fake {
        fn now(&self) -> Option<UtcMillis> {
            self.time
        }

        fn step(&mut self, to: UtcMillis) {
            self.time = Some(to);
            self.steps.push(to);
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
            Heard {
                offset_ms: None,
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
        sync.heard(sample(1_900, t + ms(800)), t + ms(800), &clock);
        sync.wake(&mut clock, t + ms(1_000));
        assert_eq!(clock.steps, [UtcMillis(2_100)]);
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

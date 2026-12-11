//! Timers for the parts of a draw, in the renderer.
//!
//! Without the `on` feature every call is empty. With it, `enter` starts a part and dropping
//! the guard ends it. Parts nest, and a part's time excludes the parts inside it, so the
//! totals add up to the time spent under the outermost guards.

#![forbid(unsafe_code)]

/// The parts of a draw. A part's time is kept apart from the parts it nests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The caller's change to the component, before any drawing.
    Change,
    /// Slint's line renderer, less every part below: building the scene, layout, shaping and
    /// stepping through the lines.
    Walk,
    /// Slint drawing a line into grey pixels, glyphs drawn from the cache included.
    Blend,
    /// A line of greys reduced to 4-bit levels.
    Reduce,
    /// A row of levels compared with the kept frame.
    Compare,
}

/// Every part, in the order of `Part`.
pub const PARTS: [Part; 5] = [
    Part::Change,
    Part::Walk,
    Part::Blend,
    Part::Reduce,
    Part::Compare,
];

impl Part {
    pub fn name(self) -> &'static str {
        match self {
            Part::Change => "change",
            Part::Walk => "walk",
            Part::Blend => "blend",
            Part::Reduce => "reduce",
            Part::Compare => "compare",
        }
    }
}

/// What each part took since the last `start`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Time in each part, in the order of `PARTS`, in nanoseconds.
    pub ns: [u64; PARTS.len()],
    /// How many times each part was entered.
    pub calls: [u32; PARTS.len()],
}

impl Report {
    pub fn us(&self, part: Part) -> u64 {
        self.ns[part as usize] / 1000
    }

    pub fn calls(&self, part: Part) -> u32 {
        self.calls[part as usize]
    }

    /// The time in all parts.
    pub fn total_us(&self) -> u64 {
        self.ns.iter().sum::<u64>() / 1000
    }

    /// How many guards were taken, each of which reads the clock twice.
    pub fn guards(&self) -> u64 {
        self.calls.iter().map(|&c| u64::from(c)).sum()
    }
}

#[cfg(feature = "on")]
mod on {
    use super::{PARTS, Part, Report};
    use std::cell::{Cell, RefCell};
    use std::sync::OnceLock;
    use std::time::Instant;

    static CLOCK: OnceLock<fn() -> u64> = OnceLock::new();

    /// Reads time from `clock`, in nanoseconds, in place of `Instant`: a device may have a
    /// cheaper clock, and a guard reads it twice.
    pub fn set_clock(clock: fn() -> u64) {
        let _ = CLOCK.set(clock);
    }

    struct State {
        base: Instant,
        /// The nanosecond, from `base`, at which the open part began or resumed.
        since: u64,
        open: Vec<Part>,
        report: Report,
    }

    thread_local! {
        static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
        static ON: Cell<bool> = const { Cell::new(false) };
    }

    fn with(f: impl FnOnce(&mut State)) {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            f(s.get_or_insert_with(|| State {
                base: Instant::now(),
                since: 0,
                open: Vec::with_capacity(16),
                report: Report::default(),
            }));
        });
    }

    impl State {
        /// Charges the time since the last change to the open part.
        fn charge(&mut self) {
            let now = match CLOCK.get() {
                Some(clock) => clock(),
                None => self.base.elapsed().as_nanos() as u64,
            };
            if let Some(&part) = self.open.last() {
                self.report.ns[part as usize] += now - self.since;
            }
            self.since = now;
        }
    }

    #[must_use = "a part ends when its guard drops"]
    pub struct Guard(bool);

    pub fn enter(part: Part) -> Guard {
        if !ON.get() {
            return Guard(false);
        }
        with(|s| {
            s.charge();
            s.open.push(part);
            s.report.calls[part as usize] += 1;
        });
        Guard(true)
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            if self.0 {
                with(|s| {
                    s.charge();
                    s.open.pop();
                });
            }
        }
    }

    /// Starts timing on this thread, from nothing.
    pub fn start() {
        with(|s| {
            s.report = Report::default();
            s.open.clear();
        });
        ON.set(true);
    }

    /// Stops timing on this thread and returns what it found.
    pub fn stop() -> Report {
        ON.set(false);
        let mut report = Report::default();
        with(|s| report = std::mem::take(&mut s.report));
        debug_assert_eq!(report.ns.len(), PARTS.len());
        report
    }
}

#[cfg(not(feature = "on"))]
mod on {
    use super::{Part, Report};

    pub struct Guard;

    #[inline(always)]
    pub fn enter(_: Part) -> Guard {
        Guard
    }

    #[inline(always)]
    pub fn set_clock(_: fn() -> u64) {}

    #[inline(always)]
    pub fn start() {}

    #[inline(always)]
    pub fn stop() -> Report {
        Report::default()
    }
}

pub use on::{Guard, enter, set_clock, start, stop};

/// Whether the timers are compiled in.
pub const ON: bool = cfg!(feature = "on");

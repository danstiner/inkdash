//! Timings of the hot loops, printed in one line the desktop and the device share.

#![forbid(unsafe_code)]

mod pure;
mod slint;

use std::borrow::Cow;
use std::fmt;
use std::hint::black_box;
use std::time::Instant;

pub use pure::{Chip as NullChip, chip as null_chip, pure};
pub use slint::{draws_of_pages, slint};

/// What `measure` found for one case.
pub struct Sample {
    pub name: Cow<'static, str>,
    pub best_us: u64,
    pub median_us: u64,
    pub runs: u32,
    /// How many `unit`s one run works through.
    pub units: u64,
    pub unit: &'static str,
}

/// Runs `f` `runs` times after one unmeasured run.
pub fn measure(
    name: &'static str,
    unit: &'static str,
    units: u64,
    runs: u32,
    mut f: impl FnMut(),
) -> Sample {
    black_box(&mut f)();
    let mut us: Vec<u64> = (0..runs.max(1))
        .map(|_| {
            let start = Instant::now();
            black_box(&mut f)();
            start.elapsed().as_micros() as u64
        })
        .collect();
    us.sort_unstable();
    Sample {
        name: name.into(),
        best_us: us[0],
        median_us: us[us.len() / 2],
        runs: us.len() as u32,
        units,
        unit,
    }
}

impl fmt::Display for Sample {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ns = self.best_us as f64 * 1000.0 / self.units.max(1) as f64;
        write!(
            f,
            "bench [{}]: {} us best, {} us median of {} ({ns:.1} ns/{})",
            self.name, self.best_us, self.median_us, self.runs, self.unit
        )
    }
}

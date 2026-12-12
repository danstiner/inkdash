//! Our log lines: seconds since boot, the level's letter, a label, the message.
//!
//! ```text
//!      8.406 I page: start -> dashboard: 2919 ms in all
//! ```
//!
//! Every call names its label with `target:`, one of `LABELS`; `desktop/tests/log_targets.rs`
//! holds the sources to it. A crate that logs through `log` prints its own name instead, at warn
//! and above. ESP-IDF's own lines come through its C logger, not this one.

use std::io::Write;

use esp_idf_svc::systime::EspSystemTime;
use log::{Level, LevelFilter, Metadata, Record};

/// The subsystems that log. `bench` is the benchmark build's.
const LABELS: &[&str] = &[
    "app",
    "page",
    "dashboard",
    "panel",
    "wifi",
    "link",
    "update",
    "clock",
    "fonts",
    "touch",
    "sensor",
    "heap",
    "bench",
];

/// What our own lines print: debug in a `debug-log` build, info otherwise.
const LEVEL: LevelFilter = if cfg!(feature = "debug-log") {
    LevelFilter::Debug
} else {
    LevelFilter::Info
};

struct Logger;

impl log::Log for Logger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        let ours = LABELS.contains(&metadata.target());
        metadata.level() <= if ours { LEVEL } else { LevelFilter::Warn }
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let target = record.target();
        let label = if LABELS.contains(&target) {
            target
        } else {
            target.split("::").next().unwrap_or(target)
        };
        let letter = match record.level() {
            Level::Error => 'E',
            Level::Warn => 'W',
            Level::Info => 'I',
            Level::Debug => 'D',
            Level::Trace => 'T',
        };
        // The time is read under the lock, so lines come out in the order of their times.
        let mut out = std::io::stdout().lock();
        let up = EspSystemTime.now();
        let _ = writeln!(
            out,
            "{:6}.{:03} {letter} {label}: {}",
            up.as_secs(),
            up.subsec_millis(),
            record.args()
        );
    }

    fn flush(&self) {}
}

/// Installs the logger. Call it first.
pub fn init() {
    // A second install fails and leaves the first.
    let _ = log::set_logger(&Logger);
    log::set_max_level(LEVEL);
}

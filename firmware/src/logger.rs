//! Our log lines: seconds since boot, the level's letter, a label, the message.
//!
//! ```text
//!      8.406 I page: start -> dashboard: 2919 ms in all
//! ```
//!
//! Our own lines come from the `inklog` macros, whose label is the target; a library's line prints
//! its module path. The logger prints every record it gets: the one global level, set in `init`,
//! is the only filter. ESP-IDF's own lines come through its C logger, not this one.

use std::io::Write;

use esp_idf_svc::systime::EspSystemTime;
use log::{Level, LevelFilter, Metadata, Record};

/// Info, or debug in a `debug-log` build. Libraries' lines follow it too.
const LEVEL: LevelFilter = if cfg!(feature = "debug-log") {
    LevelFilter::Debug
} else {
    LevelFilter::Info
};

struct Logger;

impl log::Log for Logger {
    fn enabled(&self, _: &Metadata) -> bool {
        true
    }

    fn log(&self, record: &Record) {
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
            "{:6}.{:03} {letter} {}: {}",
            up.as_secs(),
            up.subsec_millis(),
            record.target(),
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

//! Our log lines: seconds since boot, the level's letter, the target (the module path), the message.
//!
//! ```text
//!      8.406 I firmware: page start -> dashboard: 2919 ms in all
//! ```
//!
//! The logger prints every record it gets, at the one global level set in `init`, except those
//! of ESP-IDF's Rust crates (`esp_idf_*`), which print only from WARN up. Their debug lines
//! carry the Wi-Fi configuration, the network's name among it, and addresses. ESP-IDF's own C
//! lines come through its C logger, not this one (see `net::quiet_idf`).
//!
//! Each line goes to the console and, once `kept_log::open` has run, into the kept store, by
//! the same rule: what the console shows is what the store keeps.

use std::fmt::{self, Write as _};
use std::io::Write;

use esp_idf_svc::systime::EspSystemTime;
use log::{Level, LevelFilter, Metadata, Record};

use crate::kept_log;

/// Info, or debug in a `debug-log` build, for every crate.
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
        if record.level() > Level::Warn && record.target().starts_with("esp_idf_") {
            return;
        }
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
        // The line is formatted once, straight to the console, and copied as it goes into a
        // buffer on the stack for the store. The store is pushed under the console's lock too,
        // so it holds the lines in the order they were printed.
        let mut line = Tee::new(&mut out);
        let _ = write!(
            line,
            "{:6}.{:03} {letter} {}: {}",
            up.as_secs(),
            up.subsec_millis(),
            record.target(),
            record.args()
        );
        let _ = line.console.write_all(b"\n");
        kept_log::push(record.level(), line.text());
    }

    fn flush(&self) {}
}

/// Installs the logger. Call it first.
pub fn init() {
    // A second install fails and leaves the first.
    let _ = log::set_logger(&Logger);
    log::set_max_level(LEVEL);
}

/// How much of a line the store's copy holds. A longer line is cut here, so the store's marker
/// counts the bytes from here on, and the console still shows it whole.
const COPY: usize = 512;

/// A writer that passes what it is given to the console and keeps the start of it, up to
/// [`COPY`] bytes, as the store's copy.
struct Tee<'a, W: Write> {
    console: &'a mut W,
    copy: [u8; COPY],
    len: usize,
}

impl<'a, W: Write> Tee<'a, W> {
    fn new(console: &'a mut W) -> Self {
        Self {
            console,
            copy: [0; COPY],
            len: 0,
        }
    }

    /// The copy kept so far, cut at a character boundary if the line was longer.
    fn text(&self) -> &str {
        let kept = &self.copy[..self.len];
        match std::str::from_utf8(kept) {
            Ok(text) => text,
            // Only the end can be a character cut in two: the pieces written whole are valid.
            Err(e) => std::str::from_utf8(&kept[..e.valid_up_to()]).unwrap_or(""),
        }
    }
}

impl<W: Write> fmt::Write for Tee<'_, W> {
    fn write_str(&mut self, piece: &str) -> fmt::Result {
        let _ = self.console.write_all(piece.as_bytes());
        let room = COPY - self.len;
        let take = piece.len().min(room);
        self.copy[self.len..self.len + take].copy_from_slice(&piece.as_bytes()[..take]);
        self.len += take;
        Ok(())
    }
}

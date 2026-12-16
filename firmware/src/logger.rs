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
//! Each line this logger prints also goes into the kept store once `kept_log::open` has run,
//! at the same level rule, cut to `logstore::MAX_TEXT` bytes. ESP-IDF's own C log lines and the
//! lines printed before the store opens are not kept.
//!
//! [`install_panic_hook`] puts a panic's message through the same path, and the task watchdog's
//! firing is reported on the next line logged after it (see [`esp_task_wdt_isr_user_handler`]).

use std::fmt::{self, Write as _};
use std::io::Write;
use std::panic::PanicHookInfo;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, TryLockError};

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
        // Before this line takes the console's lock: the report is a line of its own, and the
        // flag is cleared first, so it is made once.
        if WATCHDOG_FIRED.swap(false, Ordering::AcqRel) {
            log::error!(target: "task_wdt", "the task watchdog fired: a task did not run in time");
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
        // buffer for the store. The store is pushed under the console's lock too, so it holds
        // the lines in the order they were printed, and the one buffer is used by one thread
        // at a time. The console's lock is re-entrant, so the buffer's own is tried: a log
        // call from inside this one (a panic hook) gets no copy and is not kept.
        let mut copy = match COPY_BUF.try_lock() {
            Ok(copy) => Some(copy),
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        };
        let kept = copy.is_some();
        let room: &mut [u8] = match copy.as_mut() {
            Some(copy) => &mut copy[..],
            None => &mut [],
        };
        let mut line = Tee::new(&mut out, room);
        let _ = write!(
            line,
            "{:6}.{:03} {letter} {}: {}",
            up.as_secs(),
            up.subsec_millis(),
            record.target(),
            record.args()
        );
        let _ = line.console.write_all(b"\n");
        if kept {
            kept_log::push(record.level(), line.text(), line.total);
        }
    }

    fn flush(&self) {}
}

/// Installs the logger. Call it first.
pub fn init() {
    // A second install fails and leaves the first.
    let _ = log::set_logger(&Logger);
    log::set_max_level(LEVEL);
}

/// Installs a panic hook that logs the panic's place and message at error level, through the
/// logger, so the line is on the console and in the store before the abort. Call it once the
/// store is open. The default hook is not chained: it would print the same text a second time.
///
/// The hook cannot hang. The console's lock is re-entrant for the panicking thread, and another
/// thread holds it only for the length of a line. The copy buffer's and the store's locks are
/// only tried, so a panic inside a push, or while the buffer is in use, prints the line and
/// skips the store. Either way the hook returns and the panic aborts.
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(log_panic));
}

/// The panic hook: one line, `panicked at <file>:<line>:<column>: <message>`.
fn log_panic(info: &PanicHookInfo<'_>) {
    let message = info.payload_as_str().unwrap_or("(not a string)");
    match info.location() {
        Some(at) => log::error!(target: "panic", "panicked at {at}: {message}"),
        None => log::error!(target: "panic", "panicked: {message}"),
    }
}

/// Set by the task watchdog's interrupt, cleared by the next line logged.
static WATCHDOG_FIRED: AtomicBool = AtomicBool::new(false);

/// ESP-IDF's task watchdog calls this, in its interrupt, when a task has not run in time. With
/// this configuration it then prints its own report and does not restart. The report does not
/// pass through this logger, so the interrupt only sets a flag, which is all it can do: no lock,
/// no allocation, no logging. The next line logged first reports the firing, in the log and
/// the store.
///
/// The function sits in IRAM so that it runs when the flash cache is off.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".iram1.task_wdt_user")]
extern "C" fn esp_task_wdt_isr_user_handler() {
    WATCHDOG_FIRED.store(true, Ordering::Release);
}

/// How much of a line the store's copy holds: the most the store keeps of one. It may keep less,
/// to make room for its cut marker, never more.
const COPY: usize = logstore::MAX_TEXT;

/// The store's copy of the line being printed, filled by [`Tee`]. Used under the console's lock.
static COPY_BUF: Mutex<[u8; COPY]> = Mutex::new([0; COPY]);

/// A writer that passes what it is given to the console and keeps the start of it, as the
/// store's copy, and counts all of it.
struct Tee<'a, W: Write> {
    console: &'a mut W,
    copy: &'a mut [u8],
    len: usize,
    /// The bytes written in all, the copy's or not.
    total: usize,
}

impl<'a, W: Write> Tee<'a, W> {
    fn new(console: &'a mut W, copy: &'a mut [u8]) -> Self {
        Self {
            console,
            copy,
            len: 0,
            total: 0,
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
        let take = piece.len().min(self.copy.len() - self.len);
        self.copy[self.len..self.len + take].copy_from_slice(&piece.as_bytes()[..take]);
        self.len += take;
        self.total += piece.len();
        Ok(())
    }
}

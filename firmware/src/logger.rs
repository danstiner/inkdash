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
//! firing is reported on the next line logged after it, with the time it fired (see
//! [`esp_task_wdt_isr_user_handler`]).

use std::fmt::{self, Write as _};
use std::io::Write;
use std::panic::PanicHookInfo;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, TryLockError};
use std::time::Duration;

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
            let micros = u64::from(WATCHDOG_FIRED_AT.0.load(Ordering::Acquire)) << 32
                | u64::from(WATCHDOG_FIRED_AT.1.load(Ordering::Acquire));
            let at = Duration::from_micros(micros);
            log::error!(
                target: "task_wdt",
                "the task watchdog fired at {}.{:03} s: a task did not run in time",
                at.as_secs(),
                at.subsec_millis()
            );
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
/// thread holds it only for the length of a line. The copy buffer's lock is only tried, and the
/// store's is tried for at most `kept_log::PUSH_WAIT`, so a panic inside a push, or while the
/// buffer is in use, prints the line and skips the store. Either way the hook returns and the
/// panic aborts (the build's panic strategy is `panic_abort`).
///
/// A panic partway through a log line on the same thread (a `Display` impl that panics, or a
/// push) leaves the console line unfinished. The hook then starts a new line first, and the
/// store keeps no panic line, because the copy buffer is in use by the unfinished line.
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(log_panic));
}

/// The panic hook: one line, `panicked in '<thread>' at <file>:<line>:<column>: <message>`. The
/// thread is `?` when it has no name. The name is borrowed from the thread's handle, and the
/// default hook takes the same handle.
fn log_panic(info: &PanicHookInfo<'_>) {
    // The console's lock is re-entrant, so this thread gets it even from inside a log line. If
    // the copy buffer is then taken, this thread's own unfinished line is on the console.
    {
        let mut out = std::io::stdout().lock();
        if matches!(COPY_BUF.try_lock(), Err(TryLockError::WouldBlock)) {
            let _ = out.write_all(b"\n");
        }
    }
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("?");
    let message = info.payload_as_str().unwrap_or("(not a string)");
    match info.location() {
        Some(at) => log::error!(target: "panic", "panicked in '{name}' at {at}: {message}"),
        None => log::error!(target: "panic", "panicked in '{name}': {message}"),
    }
}

/// Set by the task watchdog's interrupt, cleared by the next line logged.
static WATCHDOG_FIRED: AtomicBool = AtomicBool::new(false);

/// The uptime in microseconds when the task watchdog's interrupt last ran, as the high and the
/// low 32 bits: the chip has no 64-bit atomics.
static WATCHDOG_FIRED_AT: (AtomicU32, AtomicU32) = (AtomicU32::new(0), AtomicU32::new(0));

/// ESP-IDF's task watchdog calls this, in its interrupt, when a task has not run in time. With
/// this configuration it then prints its own report and does not restart. The report does not
/// pass through this logger, so the interrupt only sets a flag and the uptime
/// (`esp_timer_get_time`, which is safe in an interrupt and with the cache off), which is all it
/// can do: no lock, no allocation, no logging. The next line logged first reports the firing and
/// its time, in the log and the store.
///
/// The function sits in IRAM so that it runs when the flash cache is off.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".iram1.task_wdt_user")]
extern "C" fn esp_task_wdt_isr_user_handler() {
    // SAFETY: `esp_timer_get_time` only reads the timer's counter, and sits in IRAM.
    let now = unsafe { esp_idf_svc::sys::esp_timer_get_time() };
    let micros = now.max(0) as u64;
    WATCHDOG_FIRED_AT
        .0
        .store((micros >> 32) as u32, Ordering::Release);
    WATCHDOG_FIRED_AT.1.store(micros as u32, Ordering::Release);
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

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
//! lines printed before the store opens are not kept. A line is printed under the console's
//! lock and pushed to the store after that lock is released, so the two locks are never held
//! together (see [`line`]).
//!
//! [`install_panic_hook`] puts a panic's message through the same path, and the task watchdog's
//! firing is reported on the next line logged after it, with the time it fired (see
//! [`esp_task_wdt_isr_user_handler`]).

use std::fmt::{self, Write as _};
use std::io::Write;
use std::panic::PanicHookInfo;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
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
        line(record);
    }

    fn flush(&self) {}
}

/// Prints `record` as one line on the console, then pushes the line's start to the store.
///
/// The console's lock is held for the line and released before the push, so no thread holds
/// the console's lock and the store's together, and none can wait for one while it holds the
/// other. The store gets the lines of different threads in the order they reach it, which can
/// differ from the console's when two threads log at once; each line carries its time.
///
/// A line logged from inside another (by a `Display` impl that logs, or by the panic hook after
/// a panic partway through a line) is printed while this thread still holds the console's lock
/// for the outer line. It is not pushed: it is on the console only.
///
/// The store's copy is on this call's stack, since another thread may print its own line
/// before this one is pushed. The function is not inlined, so a record that [`Logger::log`]
/// drops does not pay for the copy's stack.
#[inline(never)]
fn line(record: &Record) {
    let letter = match record.level() {
        Level::Error => 'E',
        Level::Warn => 'W',
        Level::Info => 'I',
        Level::Debug => 'D',
        Level::Trace => 'T',
    };
    let mut copy = LineStart::new();
    let nested = {
        let mut out = std::io::stdout().lock();
        // The time is read under the lock, so lines come out in the order of their times.
        let up = EspSystemTime.now();
        let nested = UNFINISHED.swap(true, Ordering::AcqRel);
        // The line is formatted once, straight to the console, and copied as it goes.
        let _ = write!(
            Tee {
                console: &mut out,
                copy: &mut copy,
            },
            "{:6}.{:03} {letter} {}: {}",
            up.as_secs(),
            up.subsec_millis(),
            record.target(),
            record.args()
        );
        let _ = out.write_all(b"\n");
        UNFINISHED.store(nested, Ordering::Release);
        nested
    };
    if !nested {
        kept_log::push(record.level(), copy.text(), copy.total);
    }
}

/// Whether a line is partway onto the console. It is written and read only under the console's
/// lock, so a thread that holds that lock and reads it set is inside a line of its own, whose
/// hold of the console is still in place. A line restores the value it found, so a line logged
/// from inside another leaves it set. Nothing else in the firmware holds the console's lock
/// across a log call.
static UNFINISHED: AtomicBool = AtomicBool::new(false);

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
/// The hook cannot hang. It takes the console's lock for the line and then the store's for the
/// push, never both at once, and no other thread holds one of the two while it waits for the
/// other (see [`line`] and `kept_log`'s lock). So whoever holds either is not waiting for this
/// thread:
///
/// - The console's lock is re-entrant, so a panic partway through this thread's own line gets
///   it. Another thread holds it only for the length of a line.
/// - The store's lock is not taken if this thread holds it, which is a panic in the store's own
///   code, in a push or in one of the link's calls: the push is skipped and the line is on the
///   console only. If another thread holds it (the link thread taking a batch, say), the hook
///   waits for it, a copy of at most one batch long, and the holder runs at this thread's
///   priority meanwhile if its own is lower. The line is then kept, which a `crash-test` build
///   relies on.
///
/// Either way the hook returns and the panic aborts (the build's panic strategy is
/// `panic_abort`). A thread left waiting for the store's lock, when its holder is the one that
/// panicked, waits until that abort restarts the chip.
///
/// A panic partway through a log line on the same thread (a `Display` impl that panics) leaves
/// the console line unfinished. The hook then starts a new line first, and the store keeps no
/// panic line: this thread still holds the console's lock, so the line is not pushed.
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(log_panic));
}

/// The panic hook: one line, `panicked in '<thread>' at <file>:<line>:<column>: <message>`. The
/// thread is `?` when it has no name. The name is borrowed from the thread's handle, and the
/// default hook takes the same handle.
fn log_panic(info: &PanicHookInfo<'_>) {
    // The console's lock is re-entrant, so this thread gets it even from inside a log line,
    // and a line unfinished under it is this thread's own.
    {
        let mut out = std::io::stdout().lock();
        if UNFINISHED.load(Ordering::Acquire) {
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

/// A writer that passes what it is given to the console and to the store's copy.
struct Tee<'a, W: Write> {
    console: &'a mut W,
    copy: &'a mut LineStart,
}

impl<W: Write> fmt::Write for Tee<'_, W> {
    fn write_str(&mut self, piece: &str) -> fmt::Result {
        let _ = self.console.write_all(piece.as_bytes());
        self.copy.add(piece);
        Ok(())
    }
}

/// The start of a line, as much as the store keeps of one, and the length of all of it.
struct LineStart {
    bytes: [u8; COPY],
    /// How many of `bytes` are the line's.
    len: usize,
    /// The bytes of the line in all, kept or not.
    total: usize,
}

impl LineStart {
    fn new() -> Self {
        Self {
            bytes: [0; COPY],
            len: 0,
            total: 0,
        }
    }

    /// Adds the next piece of the line, keeping what still fits.
    fn add(&mut self, piece: &str) {
        let take = piece.len().min(COPY - self.len);
        self.bytes[self.len..self.len + take].copy_from_slice(&piece.as_bytes()[..take]);
        self.len += take;
        self.total += piece.len();
    }

    /// The start kept, cut at a character boundary if the line was longer.
    fn text(&self) -> &str {
        let kept = &self.bytes[..self.len];
        match std::str::from_utf8(kept) {
            Ok(text) => text,
            // Only the end can be a character cut in two: the pieces written whole are valid.
            Err(e) => std::str::from_utf8(&kept[..e.valid_up_to()]).unwrap_or(""),
        }
    }
}

/// How much of a line the store's copy holds: the most the store keeps of one. It may keep less,
/// to make room for its cut marker, never more.
const COPY: usize = logstore::MAX_TEXT;

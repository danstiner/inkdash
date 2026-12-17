//! The device's wall clock, in UTC: set from the add-on's time, read as `SystemTime`.
//!
//! Until the clock was first set, it says nothing, whatever the chip's own count is. The link
//! thread sets it to each time the add-on sends, and nothing else sets it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use esp_idf_svc::sys;
use link::TimeBeacon;
use protocol::UtcMillis;

// ESP-IDF's `settimeofday` returns -1 only when `LIBC_TIME_SYSCALL_USE_NONE` builds the time
// functions out; `set` relies on it never failing, so that configuration does not build.
#[cfg(esp_idf_libc_time_syscall_use_none)]
compile_error!("the clock needs a time source: CONFIG_LIBC_TIME_SYSCALL_USE_NONE must not be set");

/// Whether the clock has been set since boot.
static SET: AtomicBool = AtomicBool::new(false);

/// The time, or `None` before the clock was set.
pub fn now() -> Option<UtcMillis> {
    if !SET.load(Ordering::Acquire) {
        return None;
    }
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    Some(UtcMillis(since.map_or(0, |d| {
        i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
    })))
}

/// For the link thread: sets the clock to the add-on's time, which is the time `beacon` carried
/// plus the time since it was received. A time before 1970 is refused.
pub fn set(beacon: TimeBeacon) {
    let to = beacon.at(Instant::now());
    if to.0 < 0 {
        log::error!("not setting the clock to {} ms, before 1970", to.0);
        return;
    }
    // The clock is read only to log how far it moves.
    let from = now();
    let tv = sys::timeval {
        tv_sec: (to.0.div_euclid(1000)) as _,
        tv_usec: (to.0.rem_euclid(1000) * 1000) as _,
    };
    // SAFETY: `tv` is a valid timeval for the call's duration; a null time zone is allowed.
    let result = unsafe { sys::settimeofday(&tv, std::ptr::null()) };
    // ESP-IDF's `settimeofday` returns 0 unless the time functions are built out, which the
    // build refuses, so the clock is marked set whatever it returned.
    SET.store(true, Ordering::Release);
    match from {
        None => {
            log::info!("clock set to {to}");
            log::trace!("settimeofday returned {result}");
        }
        Some(from) => log::trace!(
            "clock moved by {:+} ms, settimeofday returned {result}",
            to.0.saturating_sub(from.0)
        ),
    }
}

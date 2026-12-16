//! The device's wall clock, in UTC: set from the add-on's time, read as `SystemTime`.
//!
//! Until the clock was first set, it says nothing, whatever the chip's own count is. The link
//! thread measures each time the add-on sends. The clock is stepped at once when it was never
//! set or is more than `link::STEP_THRESHOLD` off; a smaller offset waits for the UI thread,
//! which applies it at the end of its cycle, so the time a cycle draws from does not move
//! under it.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use esp_idf_svc::sys;
use link::{TimeBeacon, TimeSync};
use protocol::UtcMillis;

/// Whether the clock has been set since boot.
static SET: AtomicBool = AtomicBool::new(false);
/// What the add-on's time says the clock should do. Both threads keep their reading of the
/// clock and the step it leads to under one hold of the lock, so neither sees the other's
/// step half done.
static SYNC: Mutex<TimeSync> = Mutex::new(TimeSync::new());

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

/// For the link thread: measures `beacon` against the clock and returns whether it stepped the
/// clock. A first time, or one far off, steps the clock now, and the caller wakes the UI. A
/// small offset is kept for `apply_pending`.
pub fn measure(beacon: TimeBeacon) -> bool {
    let (local, stepped) = {
        let mut sync = lock();
        let local = now();
        let to = sync.measure(beacon, local, Instant::now());
        (local, to.and_then(|to| Some((to, step(to)?))))
    };
    let Some((to, result)) = stepped else {
        return false;
    };
    match local {
        None => log::info!("clock set to {to}"),
        Some(from) => log::info!("clock stepped by {:+} ms", to.0.saturating_sub(from.0)),
    }
    log::trace!("settimeofday returned {result}");
    true
}

/// For the UI thread: steps the clock by the pending offset, if there is one.
pub fn apply_pending() {
    let applied = {
        let mut sync = lock();
        sync.take().and_then(|offset| {
            let to = offset.apply(now()?);
            Some((offset, step(to)?))
        })
    };
    if let Some((offset, result)) = applied {
        log::trace!("clock offset {offset} applied, settimeofday returned {result}");
    }
}

fn lock() -> std::sync::MutexGuard<'static, TimeSync> {
    SYNC.lock().unwrap_or_else(|e| e.into_inner())
}

/// Sets the clock to `to` and returns what `settimeofday` returned, for the caller to log once
/// it has dropped the lock. A time before 1970 is refused, and none is returned.
fn step(to: UtcMillis) -> Option<i32> {
    if to.0 < 0 {
        log::error!("not setting the clock to {} ms, before 1970", to.0);
        return None;
    }
    let tv = sys::timeval {
        tv_sec: (to.0.div_euclid(1000)) as _,
        tv_usec: (to.0.rem_euclid(1000) * 1000) as _,
    };
    // SAFETY: `tv` is a valid timeval for the call's duration; a null time zone is allowed.
    let result = unsafe { sys::settimeofday(&tv, std::ptr::null()) };
    // ESP-IDF's `settimeofday` returns 0 on this build. It returns -1 only when the time
    // functions are built out (`LIBC_TIME_SYSCALL_USE_NONE`), which the firmware's
    // configuration does not ask for, so the clock is marked set whatever it returned.
    SET.store(true, Ordering::Release);
    Some(result)
}

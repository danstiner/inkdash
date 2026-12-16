//! The device's wall clock, in UTC: set from the add-on's time, read as `SystemTime`.
//!
//! Until a message has set it, the clock says nothing, whatever the chip's own count is.
//! `fast-clock` makes a minute of reading pass in a second, for testing the hour, the digit
//! count and midnight; it takes the first setting only, as later ones would pull it back.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use esp_idf_svc::sys;
use protocol::UtcMillis;

/// Reading seconds per second of wall clock.
const SCALE: i64 = if cfg!(feature = "fast-clock") { 60 } else { 1 };
/// A setting that moves the clock by no more than this is skipped: the add-on's time carries
/// the network's delay, and the clock is not stepped back and forth over it.
const STEP: i64 = 1_000;

static SET: AtomicBool = AtomicBool::new(false);
/// With `fast-clock`: the reading when the wall clock was set.
static START: Mutex<i64> = Mutex::new(0);

fn wall() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// The time, or `None` before the clock was set.
pub fn now() -> Option<UtcMillis> {
    if !SET.load(Ordering::Acquire) {
        return None;
    }
    let wall = wall();
    if SCALE == 1 {
        return Some(UtcMillis(wall));
    }
    let start = *START.lock().unwrap_or_else(|e| e.into_inner());
    Some(UtcMillis(start.saturating_add((wall - start) * SCALE)))
}

/// Sets the wall clock to `to`, unless it is within `STEP` of it already. Says whether it
/// was set.
pub fn set(to: UtcMillis) -> bool {
    let set = SET.load(Ordering::Acquire);
    if SCALE != 1 && set {
        return false;
    }
    let jump = now().map_or(i64::MAX, |n| to.0 - n.0);
    if jump.abs() <= STEP {
        return false;
    }
    let tv = sys::timeval {
        tv_sec: (to.0.div_euclid(1000)) as _,
        tv_usec: (to.0.rem_euclid(1000) * 1000) as _,
    };
    // SAFETY: `tv` is a valid timeval for the call's duration; a null time zone is allowed.
    let rc = unsafe { sys::settimeofday(&tv, std::ptr::null()) };
    if rc != 0 {
        log::error!("settimeofday failed ({rc})");
        return false;
    }
    *START.lock().unwrap_or_else(|e| e.into_inner()) = to.0;
    SET.store(true, Ordering::Release);
    if set {
        log::info!("synced, jump {jump:+} ms");
    } else {
        log::info!("set to {to}");
    }
    true
}

/// How long to wait, in real time, for `reading` to pass: rounded up to a millisecond.
pub fn real(reading: Duration) -> Duration {
    let ms = u64::try_from(reading.as_millis()).unwrap_or(u64::MAX);
    Duration::from_millis(ms.div_ceil(SCALE as u64).max(1))
}

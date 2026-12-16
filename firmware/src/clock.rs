//! The device's wall clock, in UTC: set from the add-on's time, read as `SystemTime`.
//!
//! Until a message has set it, the clock says nothing, whatever the chip's own count is. The
//! UI thread steps it, at the top of its cycle, to the add-on's time heard since.
//! `fast-clock` makes a minute of reading pass in a second, for testing the hour, the digit
//! count and midnight; it takes the first setting only, as later ones would pull it back.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use esp_idf_svc::sys;
use protocol::UtcMillis;
use timesync::{ClockSync, Measured, Reading, Sample, WallClock};

/// A step over this many milliseconds is logged at info; smaller ones show in the offsets.
const JUMP_LOGGED: i64 = 1_000;
/// Reading seconds per second of wall clock.
const SCALE: i64 = if cfg!(feature = "fast-clock") { 60 } else { 1 };

static SET: AtomicBool = AtomicBool::new(false);
/// With `fast-clock`: the reading when the wall clock was set.
static START: Mutex<i64> = Mutex::new(0);
/// The add-on's time against the clock's. The link thread measures it and the UI thread
/// applies it; the lock keeps the two apart.
static SYNC: Mutex<ClockSync> = Mutex::new(ClockSync::new());

/// The time, or `None` before the clock was set.
pub fn now() -> Option<UtcMillis> {
    System.now()
}

/// Measures the add-on's time against the clock and keeps it to be applied at the UI's next
/// wake. Says by how much the clock is off and whether the UI must wake for it.
pub fn heard(sample: Sample) -> Measured {
    // With `fast-clock` the clock runs 60 times fast, so it is always off by more than a
    // wake's limit: once it is set, the add-on's time is not looked at.
    if SCALE != 1 && SET.load(Ordering::Acquire) {
        return Measured {
            offset_ms: None,
            since_last: None,
            unapplied: false,
            wake: false,
        };
    }
    let measured = lock().heard(sample, Instant::now(), &System);
    match (measured.offset_ms, measured.since_last) {
        (Some(offset), Some(since)) => log::debug!(
            "clock offset {offset:+} ms, {} s since the last{}",
            since.as_secs(),
            if measured.unapplied {
                ", the last unapplied"
            } else {
                ""
            }
        ),
        (Some(offset), None) => log::debug!("clock offset {offset:+} ms"),
        _ => {}
    }
    measured
}

/// Applies the time waiting to be applied, if any, and gives the time this cycle reads. Called
/// from the UI thread alone, at the top of its cycle.
pub fn wake() -> Reading {
    let before = System.now();
    let reading = {
        let mut sync = lock();
        sync.wake(&mut System, Instant::now())
    };
    if reading.stepped {
        match (before, reading.now) {
            (None, Some(to)) => log::info!("set to {to}"),
            (Some(from), Some(to)) if (to.0 - from.0).abs() > JUMP_LOGGED => {
                log::info!("synced, jump {:+} ms", to.0 - from.0);
            }
            _ => {}
        }
    }
    reading
}

fn lock() -> std::sync::MutexGuard<'static, ClockSync> {
    SYNC.lock().unwrap_or_else(|e| e.into_inner())
}

/// The chip's wall clock.
struct System;

impl WallClock for System {
    fn now(&self) -> Option<UtcMillis> {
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

    /// With `fast-clock` only the first step is made, as later ones would pull the clock back.
    fn step(&mut self, to: UtcMillis) -> bool {
        let set = SET.load(Ordering::Acquire);
        if SCALE != 1 && set {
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
        true
    }
}

fn wall() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// How long to wait, in real time, for `reading` to pass: rounded up to a millisecond.
pub fn real(reading: Duration) -> Duration {
    let ms = u64::try_from(reading.as_millis()).unwrap_or(u64::MAX);
    Duration::from_millis(ms.div_ceil(SCALE as u64).max(1))
}

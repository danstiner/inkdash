//! The log's store, kept in PSRAM across a restart.
//!
//! The logger copies each line it prints into a [`logstore::Store`] over 64 KiB of PSRAM that a
//! restart does not clear. [`open`] starts it, early in `main`, and [`push`] adds a line. A line
//! printed before `open` is not in the store, which is why `open` is the first thing `main` does
//! after installing the logger. [`Source`] hands the lines to the link, which sends them to the
//! add-on.
//!
//! The bytes are in ESP-IDF's PSRAM no-init segment (`SPIRAM_ALLOW_NOINIT_SEG_EXTERNAL_MEMORY`
//! in `sdkconfig.defaults`), which start-up neither zeroes nor loads. So the store is where it
//! was after a software restart, a panic or a watchdog reset. A power cycle leaves random bytes,
//! which `Store::open` finds unreadable and replaces; whether a brown-out keeps it is not
//! counted on. The segment's address is the app's flash footprint rounded up to 64 KiB (the
//! PSRAM window shares its addresses with the flash mappings), so a build whose text and read-only
//! data come to another number of such pages finds the store somewhere else and starts a new one.
//!
//! The S3's data cache is write-back, and a restart does not write it back to PSRAM. So after
//! each push the bytes the push wrote are written back by hand with `esp_cache_msync`, the
//! record first and then the header slot that names it, the order the store's guarantee relies
//! on. Without it the newest lines, or the header that counts them, could be lost at a panic or
//! a watchdog reset, or reach PSRAM in the wrong order.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};

use esp_idf_svc::sys;
use link::{Logs, Taken};
use logstore::{Opened, Store};

use crate::rtc;

/// The size in bytes of the PSRAM the log is kept in.
const SIZE: usize = 64 * 1024;

/// The bytes at the start of that PSRAM the store leaves alone. The segment starts at the first
/// byte of the PSRAM chip, and at every start-up ESP-IDF's PSRAM timing tuning writes a 64-byte
/// test pattern there (`MSPI_TIMING_PSRAM_TEST_DATA_ADDR` is 0 on the S3), which would wipe the
/// store's header. A kilobyte keeps well clear of it and stays a whole number of cache lines.
const GUARD: usize = 1024;

const _: () = assert!(SIZE - GUARD >= logstore::MIN_BYTES && SIZE - GUARD <= logstore::MAX_BYTES);

/// Opens the store over the kept bytes and logs one line saying what was found. Call it once,
/// right after the logger is installed.
///
/// # Panics
///
/// Panics if called a second time.
pub fn open() {
    // A new store's id comes from the hardware RNG, which is random enough without the radio
    // up; a kept store keeps its own id.
    // SAFETY: `esp_random` has no preconditions.
    let id = unsafe { sys::esp_random() };
    // What `open` writes (the header, and the zeroed slots of a new store) goes to PSRAM as it
    // is written.
    let (store, opened) = Store::open_with(take_bytes(), id, &mut write_back);
    let (id, boot) = (store.id(), store.boot());
    *lock() = Some(store);
    let reason = rtc::reset_reason();
    match opened {
        Opened::Kept {
            records,
            damaged: 0,
        } => {
            log::info!(
                "log: kept {records} lines of the store {id:08x}, boot {boot}, restart: {reason}"
            );
        }
        Opened::Kept { records, damaged } => {
            log::warn!(
                "log: kept {records} lines of the store {id:08x}, dropped {damaged} damaged, boot {boot}, restart: {reason}"
            );
        }
        Opened::Fresh => {
            log::info!("log: new store {id:08x}, nothing readable was kept, restart: {reason}");
        }
    }
}

/// Adds a line to the store, at the level's number. `text` is the start of the line, which is
/// `full_len` bytes long in all. It does nothing until [`open`] has run, and nothing if the
/// store is already being pushed to by this thread. The lock is held only for the push, which
/// copies the text, writes the cache back and does not allocate.
pub fn push(level: log::Level, text: &str, full_len: usize) {
    // `try_lock`, not `lock`: the mutex is not re-entrant, so a push from inside a push (a
    // panic hook that logs, say) would wait for itself for ever. The inner line is skipped.
    // The logger pushes under the console's lock, so no other thread holds this one.
    let mut guard = match STORE.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => return,
    };
    if let Some(store) = guard.as_mut() {
        store.push_with(level as u8, text, full_len, &mut write_back);
    }
}

/// The link's source of log lines: the store, read under its lock for one call at a time.
///
/// The lock is never held across a call to the logger. A line logged by another thread while a
/// call holds it is on the console and skipped by [`push`], which only tries the lock. The
/// calls are short (a copy of at most one batch out of PSRAM, with a write back only if a
/// damaged record is dropped or an acknowledgement frees lines). Nothing in them allocates: the
/// lock's one-off allocation was made by [`open`], which takes it first.
#[derive(Default)]
pub struct Source {
    /// The batch taken and not yet acknowledged, to say what an acknowledgement kept.
    taken: Option<Taken>,
}

impl Logs for Source {
    fn batch(&mut self, store: Option<u32>, from: u32, out: &mut [u8]) -> Option<Taken> {
        let taken = {
            let mut guard = lock();
            let kept = guard.as_mut()?;
            let batch = kept.batch_with(store, from, out.len(), &mut write_back);
            if batch.is_empty() {
                return None;
            }
            let len = batch.encode_into(out)?;
            Taken {
                store: batch.store(),
                boot: batch.boot(),
                first: batch.first(),
                lost: batch.lost(),
                next: batch.next(),
                len,
            }
        };
        self.taken = Some(taken);
        Some(taken)
    }

    fn acknowledge(&mut self, store: u32, next: u32) {
        let boot = {
            let mut guard = lock();
            let Some(kept) = guard.as_mut() else { return };
            kept.acknowledge_with(store, next, &mut write_back);
            kept.boot()
        };
        #[cfg(feature = "count-allocs")]
        count_batch();
        // An event, not routine: lines of an earlier boot (a crash's, say) reached the add-on.
        // Logged after the lock is released, so the line is kept.
        if let Some(taken) = self.taken.take_if(|t| t.store == store && t.next == next)
            && taken.boot != boot
        {
            log::info!(
                "log: the add-on kept {} lines of boot {}, this is boot {boot}",
                taken.next - taken.first,
                taken.boot
            );
        }
    }
}

/// The batches acknowledged so far.
#[cfg(feature = "count-allocs")]
static ACKNOWLEDGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// In a `count-allocs` build, each acknowledged batch leaves one line to send, so batches go on
/// one after another. The allocations of the 100 batches after the fifth are logged once: a
/// batch is allocation-free if the count is as low as the other threads' own work (they share
/// the counters).
#[cfg(feature = "count-allocs")]
fn count_batch() {
    use std::sync::atomic::Ordering;
    const WARM: u32 = 5;
    const WINDOW: u32 = 100;
    let n = ACKNOWLEDGED.fetch_add(1, Ordering::Relaxed) + 1;
    if n == WARM {
        crate::alloc::reset();
    } else if n == WARM + WINDOW {
        crate::alloc::log_allocs("log batches");
    }
    if n <= WARM + WINDOW {
        log::info!("log: batch {n} acknowledged");
    }
}

/// The bytes' cache line size, which `sdkconfig.defaults` sets (`ESP32S3_DATA_CACHE_LINE_64B`).
/// The bytes are aligned to it, and a smaller line divides it.
const LINE: usize = 64;

/// `ESP_CACHE_MSYNC_FLAG_DIR_C2M`: write the cache back to memory.
const MSYNC_C2M: i32 = 1 << 2;

unsafe extern "C" {
    /// ESP-IDF's `esp_cache_msync`, which the bindings do not include. With the C2M direction
    /// it writes the cache lines of `[addr, addr + size)` back to memory. Without the
    /// `UNALIGNED` flag, `addr` and `size` must be multiples of the cache line size.
    fn esp_cache_msync(addr: *mut core::ffi::c_void, size: usize, flags: i32) -> sys::esp_err_t;
}

/// Writes the cache lines of `range`, a range of the store's bytes, back to PSRAM. The range
/// is widened to whole lines. A line that also holds the bytes next to it writes them back too,
/// which does no harm.
fn write_back(range: core::ops::Range<usize>) {
    // The store's bytes start `GUARD` bytes into the static, a whole number of lines.
    let start = GUARD + range.start / LINE * LINE;
    let end = GUARD + range.end.div_ceil(LINE) * LINE;
    // The static is `LINE`-aligned and `SIZE` is a multiple of `LINE`, so the widened range
    // stays inside it.
    debug_assert!(end <= SIZE);
    // SAFETY: `start..end` is inside `BYTES`, which is PSRAM behind the data cache, so the
    // call is valid for it; it is aligned to the line size as the call requires. The call only
    // writes cache lines back to memory: it changes no byte the program sees. `BYTES` is
    // addressed with `&raw const`, so no reference to it is made.
    let err = unsafe {
        esp_cache_msync(
            (&raw const BYTES.0)
                .cast::<u8>()
                .add(start)
                .cast_mut()
                .cast(),
            end - start,
            MSYNC_C2M,
        )
    };
    // It fails only for an address the cache does not serve, which `BYTES` is not. Logging
    // here would recurse into the push.
    debug_assert_eq!(err, 0);
}

/// The store, once opened.
static STORE: Mutex<Option<Store<'static>>> = Mutex::new(None);

/// The store's lock. A panic while it was held leaves the store as `logstore` keeps it, always
/// readable, so the lock is taken over rather than refused.
fn lock() -> MutexGuard<'static, Option<Store<'static>>> {
    STORE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The store's bytes, in the PSRAM no-init segment. Nothing initialises them, and only
/// [`take_bytes`] touches them.
#[unsafe(link_section = ".ext_ram_noinit")]
static mut BYTES: Aligned = Aligned([0; SIZE]);

/// The bytes, aligned to the cache line so that [`write_back`] takes whole lines.
#[repr(align(64))]
struct Aligned([u8; SIZE]);

const _: () = assert!(
    SIZE.is_multiple_of(LINE) && GUARD.is_multiple_of(LINE) && align_of::<Aligned>() == LINE
);

/// Set once the bytes are lent out.
static TAKEN: AtomicBool = AtomicBool::new(false);

/// Lends the bytes out, once.
fn take_bytes() -> &'static mut [u8] {
    assert!(
        !TAKEN.swap(true, Ordering::AcqRel),
        "the log's bytes are lent out once"
    );
    // SAFETY: `TAKEN` was clear, so this is the only reference ever made to `BYTES`, and it is
    // `'static`. `GUARD` is inside `BYTES`, so the slice from it to the end is too. The bytes
    // hold whatever the last run or the power-on left; every `u8` pattern is valid and
    // `Store::open` reads them as untrusted. The section is NOLOAD, so the initialiser above is
    // never copied in and does not overwrite what a restart kept.
    unsafe {
        std::slice::from_raw_parts_mut((&raw mut BYTES.0).cast::<u8>().add(GUARD), SIZE - GUARD)
    }
}

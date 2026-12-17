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
//!
//! The store keeps lines in the order they reach [`push`], which can differ from the order on
//! the console when two threads log at once: each line carries its own time, and a line's
//! sequence number is not an ordering by time.
//!
//! One lock guards the store, and a push waits for it, so no line is left out because the link
//! is reading. See [`hold`] for why no task can wait on it for ever.

use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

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
    // The lines below are logged after the lock is released.
    let mut held = hold().expect("nothing holds the log's lock at open");
    *held.store = Some(store);
    drop(held);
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
/// `full_len` bytes long in all. It does nothing until [`open`] has run.
///
/// The push waits for the store's lock, which the link's calls into [`Source`] hold for a copy
/// of at most one batch. The one line it leaves out is a line logged by the task that holds the
/// lock (a panic in the store's own code, say), which would wait for itself: that line is on the
/// console only. The caller must not hold the console's lock (see [`hold`]). The lock is held
/// only for the push, which copies the text, writes the cache back and does not allocate.
pub fn push(level: log::Level, text: &str, full_len: usize) {
    let Some(mut held) = hold() else { return };
    if let Some(store) = held.store.as_mut() {
        store.push_with(level as u8, text, full_len, &mut write_back);
    }
}

/// The link's source of log lines: the store, read under its lock for one call at a time.
///
/// A call holds the lock for a copy of at most one batch out of PSRAM, with a write back only
/// if a damaged record is dropped or an acknowledgement frees lines. A call with nothing
/// waiting holds it for a look at the store's counts. A line logged by another thread meanwhile
/// waits for the call to end (see [`push`]). Nothing is logged while the lock is held: what a
/// call has to say, it logs after it lets go. Nothing in the calls allocates: the lock's one-off
/// allocation was made by [`open`], which takes it first.
#[derive(Default)]
pub struct Source {
    /// The batch taken and not yet acknowledged, to say what an acknowledgement kept.
    taken: Option<Taken>,
    /// The boot of an earlier run whose lines the add-on has kept, and how many, until a batch
    /// of a later boot is acknowledged.
    earlier: Option<(u32, u32)>,
}

impl Logs for Source {
    fn batch(&mut self, store: Option<u32>, from: u32, out: &mut [u8]) -> Option<Taken> {
        // `batch_with` panics on a buffer too small for a record, where the link asks for none.
        if out.len() < 2 + logstore::MAX_TEXT {
            return None;
        }
        let taken = take(store, from, out)?;
        self.taken = Some(taken);
        Some(taken)
    }

    fn acknowledge(&mut self, store: u32, next: u32) {
        let now = acknowledged(store, next);
        // The lock is released: from here the call may log.
        #[cfg(feature = "count-allocs")]
        count_batch();
        // The add-on answers with the lines it holds, which can be past the batch taken.
        if let Some(taken) = self.taken.take_if(|t| t.store == store && next >= t.next)
            && let Some((id, boot)) = now
        {
            self.kept_by_add_on(taken, id, boot);
        }
    }
}

impl Source {
    /// An acknowledgement of `taken`, a batch of the store `id` whose current boot is `boot`.
    /// Counts the lines of an earlier boot (a crash's, say) that reached the add-on, and logs
    /// the total once, as an event, when a batch of a later boot is acknowledged. The count is
    /// of the batches taken: lines past a batch that the add-on already held are not in it,
    /// since their boot is not known here.
    fn kept_by_add_on(&mut self, taken: Taken, id: u32, boot: u32) {
        if taken.store != id {
            self.earlier = None;
            return;
        }
        if let Some((earlier, lines)) = self.earlier.take_if(|e| e.0 != taken.boot) {
            log::info!("log: the add-on kept {lines} lines of boot {earlier}, this is boot {boot}");
        }
        if taken.boot != boot {
            let (_, lines) = self.earlier.get_or_insert((taken.boot, 0));
            *lines = lines.saturating_add(taken.next - taken.first);
        }
    }
}

/// Acknowledges the lines before `next` of the store `store`, under its lock. Returns the
/// store's id and boot, if the store is open.
fn acknowledged(store: u32, next: u32) -> Option<(u32, u32)> {
    let mut held = hold()?;
    held.count_allocs();
    let kept = held.store.as_mut()?;
    kept.acknowledge_with(store, next, &mut write_back);
    Some((kept.id(), kept.boot()))
}

/// Takes the next batch out of the store, under its lock, if a line waits.
fn take(store: Option<u32>, from: u32, out: &mut [u8]) -> Option<Taken> {
    let mut held = hold()?;
    held.count_allocs();
    let kept = held.store.as_mut()?;
    let batch = kept.batch_with(store, from, out.len(), &mut write_back);
    if batch.is_empty() {
        return None;
    }
    let len = batch.encode_into(out)?;
    Some(Taken {
        store: batch.store(),
        boot: batch.boot(),
        first: batch.first(),
        lost: batch.lost(),
        next: batch.next(),
        len,
    })
}

/// The allocations, internal and PSRAM, made by the source's calls while they hold the lock,
/// since the warm-up ended. Other threads can allocate meanwhile, so these are counts of every
/// thread's allocations in those windows, which the lock keeps short.
#[cfg(feature = "count-allocs")]
static SOURCE_ALLOCS: [std::sync::atomic::AtomicUsize; 2] = [
    std::sync::atomic::AtomicUsize::new(0),
    std::sync::atomic::AtomicUsize::new(0),
];

/// The batches acknowledged so far.
#[cfg(feature = "count-allocs")]
static ACKNOWLEDGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// In a `count-allocs` build, each acknowledged batch leaves one line to send, so batches go on
/// one after another. The allocations the source's own calls made in the 100 batches after the
/// fifth are logged once; the session's per-frame allocations are not in it. A batch is
/// allocation-free if both counts are 0.
#[cfg(feature = "count-allocs")]
fn count_batch() {
    const WARM: u32 = 5;
    const WINDOW: u32 = 100;
    let n = ACKNOWLEDGED.fetch_add(1, Ordering::Relaxed) + 1;
    if n == WARM {
        for total in &SOURCE_ALLOCS {
            total.store(0, Ordering::Relaxed);
        }
    } else if n == WARM + WINDOW {
        let [internal, psram] = SOURCE_ALLOCS.each_ref().map(|t| t.load(Ordering::Relaxed));
        log::info!(
            "log: the source's calls made {internal} allocations in internal memory and {psram} in PSRAM over {WINDOW} batches"
        );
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

/// Takes the store's lock, waiting for it, or returns `None` if the calling task already holds
/// it: the lock is not re-entrant, so that task would wait for itself for ever.
///
/// The wait ends. Nothing done under the lock logs, prints or takes another lock of ours, and
/// no caller holds the console's lock when it asks for this one (the logger releases the
/// console before it pushes). So the holder is never waiting for a task that waits here: it is
/// in a push or in one of [`Source`]'s calls, a copy and a few cache write-backs long. The lock
/// is ESP-IDF's pthread mutex, a FreeRTOS mutex with priority inheritance, so a holder of a
/// lower priority runs at the waiting task's priority until it lets go. A holder that panics
/// does not let go: its panic hook gets `None` here, and the abort that follows restarts the
/// chip.
///
/// A panic while the lock was held leaves the store as `logstore` keeps it, always readable,
/// so a poisoned lock is taken over rather than refused.
fn hold() -> Option<Held> {
    let me = current_task();
    // A task's handle is stored only by that task, and only while it holds the lock, so this
    // comparison is exact whatever other tasks store meanwhile.
    if HOLDER.load(Ordering::Relaxed) == me {
        return None;
    }
    let store = STORE.lock().unwrap_or_else(PoisonError::into_inner);
    HOLDER.store(me, Ordering::Relaxed);
    Some(Held {
        store,
        #[cfg(feature = "count-allocs")]
        allocs_from: None,
    })
}

/// The store under its lock, held by the task that [`HOLDER`] names until this is dropped.
struct Held {
    store: MutexGuard<'static, Option<Store<'static>>>,
    /// The allocation counts when [`Held::count_allocs`] was called.
    #[cfg(feature = "count-allocs")]
    allocs_from: Option<[usize; 2]>,
}

impl Held {
    /// In a `count-allocs` build, adds the allocations made from here until the lock is
    /// released to [`SOURCE_ALLOCS`]. Does nothing in other builds.
    fn count_allocs(&mut self) {
        #[cfg(feature = "count-allocs")]
        {
            self.allocs_from = Some(crate::alloc::calls());
        }
    }
}

impl Drop for Held {
    /// Clears [`HOLDER`] while the lock is still held: the guard is dropped, and the lock
    /// released, after this returns. Cleared any later, it could wipe the next holder's mark.
    /// A held lock that was counting adds its allocations here, still under the lock.
    fn drop(&mut self) {
        #[cfg(feature = "count-allocs")]
        if let Some(before) = self.allocs_from {
            let after = crate::alloc::calls();
            for ((total, before), after) in SOURCE_ALLOCS.iter().zip(before).zip(after) {
                total.fetch_add(after.wrapping_sub(before), Ordering::Relaxed);
            }
        }
        HOLDER.store(ptr::null_mut(), Ordering::Relaxed);
    }
}

/// The FreeRTOS task that holds the store's lock, or null. Only the holder writes it: its own
/// handle once it has the lock, and null before it releases it.
static HOLDER: AtomicPtr<sys::tskTaskControlBlock> = AtomicPtr::new(ptr::null_mut());

/// The handle of the calling FreeRTOS task, which every thread is.
fn current_task() -> sys::TaskHandle_t {
    // SAFETY: `xTaskGetCurrentTaskHandle` has no preconditions.
    unsafe { sys::xTaskGetCurrentTaskHandle() }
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

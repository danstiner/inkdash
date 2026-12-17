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

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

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
    ID.store(id, Ordering::Release);
    ACKED.store(store.acknowledged(), Ordering::Release);
    END.store(store.next(), Ordering::Release);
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

/// How long [`push`] waits for the store's lock before it skips the line.
///
/// The lock is held by the link's calls into [`Source`], each a copy of at most one batch out of
/// PSRAM and a few cache write-backs, which take well under a millisecond when the thread runs.
/// Wi-Fi tasks on core 0 can preempt that thread while it holds the lock, so the bound leaves
/// room for a few milliseconds of that. It is also the longest a push from inside a push, or
/// from the panic hook, waits on its own thread's lock before it gives up.
const PUSH_WAIT: Duration = Duration::from_millis(2);

/// Adds a line to the store, at the level's number. `text` is the start of the line, which is
/// `full_len` bytes long in all. It does nothing until [`open`] has run.
///
/// The link's reads of the store hold its lock too, so a push that finds it taken retries,
/// yielding between tries, for up to [`PUSH_WAIT`]. A line still not pushed by then, or one
/// pushed from inside a push (a panic hook that logs, say), whose own lock would never free, is
/// skipped. It stays on the console, and is counted so that the next batch's `lost` has it. The
/// lock is held only for the push, which copies the text, writes the cache back and does not
/// allocate.
pub fn push(level: log::Level, text: &str, full_len: usize) {
    // `try_lock`, not `lock`: the mutex is not re-entrant, so a push from inside a push would
    // wait for itself for ever.
    let start = Instant::now();
    let mut guard = loop {
        match STORE.try_lock() {
            Ok(guard) => break guard,
            Err(TryLockError::Poisoned(poisoned)) => break poisoned.into_inner(),
            Err(TryLockError::WouldBlock) if start.elapsed() < PUSH_WAIT => {
                std::thread::yield_now();
            }
            Err(TryLockError::WouldBlock) => {
                SKIPPED.fetch_add(1, Ordering::Relaxed);
                return;
            }
        }
    };
    if let Some(store) = guard.as_mut() {
        store.push_with(level as u8, text, full_len, &mut write_back);
        ID.store(store.id(), Ordering::Release);
        END.store(store.next(), Ordering::Release);
    }
}

/// The id of the store, kept to see without its lock whether a line waits.
static ID: AtomicU32 = AtomicU32::new(0);

/// The number after the last line pushed.
static END: AtomicU32 = AtomicU32::new(0);

/// The store's acknowledged mark.
static ACKED: AtomicU32 = AtomicU32::new(0);

/// The lines [`push`] skipped since the last batch, which that batch adds to its `lost`.
static SKIPPED: AtomicU32 = AtomicU32::new(0);

/// Whether the link has no line to take: a batch from `from` of `store` would be empty.
/// Read without the store's lock, so a pass with nothing waiting does not hold up a push. A
/// line pushed just after is taken by the next pass.
fn nothing_waits(store: Option<u32>, from: u32) -> bool {
    let acked = ACKED.load(Ordering::Acquire);
    let base = match store {
        None => acked,
        Some(id) if id == ID.load(Ordering::Acquire) => from.max(acked),
        // Another store: its numbers mean nothing here, so the store has to be asked.
        Some(_) => return false,
    };
    base >= END.load(Ordering::Acquire)
}

/// The link's source of log lines: the store, read under its lock for one call at a time.
///
/// The lock is never held across a call to the logger. A line logged by another thread while a
/// call holds it waits for the lock for up to [`PUSH_WAIT`] (see [`push`]). The calls are short
/// (a copy of at most one batch out of PSRAM, with a write back only if a damaged record is
/// dropped or an acknowledgement frees lines), and a call with nothing waiting does not take the
/// lock at all. Nothing in them allocates: the lock's one-off allocation was made by [`open`],
/// which takes it first.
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
        // `batch_with` asserts that a record fits, and must not do so inside the lock.
        if out.len() < 2 + logstore::MAX_TEXT || nothing_waits(store, from) {
            return None;
        }
        let taken = counted(|| take(store, from, out))?;
        self.taken = Some(taken);
        Some(taken)
    }

    fn acknowledge(&mut self, store: u32, next: u32) {
        let (id, boot) = counted(|| {
            let mut guard = lock();
            let kept = guard.as_mut()?;
            kept.acknowledge_with(store, next, &mut write_back);
            ACKED.store(kept.acknowledged(), Ordering::Release);
            Some((kept.id(), kept.boot()))
        })
        .unzip();
        #[cfg(feature = "count-allocs")]
        count_batch();
        // Logged after the lock is released, so the line is kept.
        if let Some(taken) = self.taken.take_if(|t| t.store == store && t.next == next)
            && let (Some(id), Some(boot)) = (id, boot)
        {
            self.kept_by_add_on(taken, id, boot);
        }
    }
}

impl Source {
    /// An acknowledgement of `taken`, a batch of the store `id` whose current boot is `boot`.
    /// Counts the lines of an earlier boot (a crash's, say) that reached the add-on, and logs
    /// the total once, as an event, when a batch of a later boot is acknowledged.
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

/// Takes the next batch out of the store, under its lock, if a line waits. The lines the logger
/// skipped are counted as lost in the batch.
fn take(store: Option<u32>, from: u32, out: &mut [u8]) -> Option<Taken> {
    let mut guard = lock();
    let kept = guard.as_mut()?;
    let batch = kept.batch_with(store, from, out.len(), &mut write_back);
    if batch.is_empty() {
        return None;
    }
    let len = batch.encode_into(out)?;
    Some(Taken {
        store: batch.store(),
        boot: batch.boot(),
        first: batch.first(),
        lost: batch
            .lost()
            .saturating_add(SKIPPED.swap(0, Ordering::AcqRel)),
        next: batch.next(),
        len,
    })
}

/// Runs a call of the source. In a `count-allocs` build, adds the allocations it made to
/// [`SOURCE_ALLOCS`].
#[cfg(not(feature = "count-allocs"))]
fn counted<T>(call: impl FnOnce() -> T) -> T {
    call()
}

#[cfg(feature = "count-allocs")]
fn counted<T>(call: impl FnOnce() -> T) -> T {
    let before = crate::alloc::calls();
    let out = call();
    let after = crate::alloc::calls();
    for ((total, before), after) in SOURCE_ALLOCS.iter().zip(before).zip(after) {
        total.fetch_add(after.wrapping_sub(before), Ordering::Relaxed);
    }
    out
}

/// The allocations, internal and PSRAM, made inside the source's calls since the warm-up ended.
/// Allocations of other threads during a call count too, but the calls are short.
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

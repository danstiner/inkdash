//! The global allocator of the `bench` and `count-allocs` builds: `System` with counters, per
//! size class and per memory.
//!
//! It allocates nothing itself: the counters are static atomics, and `mark` copies them to
//! the stack before it logs.

use std::alloc::{GlobalAlloc, Layout, System};
#[cfg(feature = "count-allocs")]
use std::sync::atomic::AtomicPtr;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use esp_idf_svc::sys;

#[cfg(feature = "bench")]
use crate::heap;

/// The size classes' upper bounds, in bytes; the last class is everything larger.
const LIMITS: [usize; 6] = [64, 256, 1024, 4096, 16 * 1024, 64 * 1024];
const CLASSES: usize = LIMITS.len() + 1;
const NAMES: [&str; CLASSES] = ["<=64", "<=256", "<=1K", "<=4K", "<=16K", "<=64K", ">64K"];
const REGIONS: [&str; 2] = ["internal", "psram"];

#[derive(Default)]
struct Counts {
    /// Allocations since the last mark.
    calls: AtomicUsize,
    /// Bytes in blocks of this class now.
    live: AtomicUsize,
    /// The most `live` has been since the last mark.
    peak: AtomicUsize,
}

impl Counts {
    const fn new() -> Self {
        Self {
            calls: AtomicUsize::new(0),
            live: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
        }
    }
}

static COUNTS: [[Counts; CLASSES]; 2] = [const { [const { Counts::new() }; CLASSES] }; 2];

/// The counting allocator.
pub struct Counting;

/// Whether `address` is in PSRAM's window.
pub fn in_psram(address: usize) -> bool {
    (sys::SOC_EXTRAM_DATA_LOW as usize..sys::SOC_EXTRAM_DATA_HIGH as usize).contains(&address)
}

fn class(size: usize) -> usize {
    LIMITS
        .iter()
        .position(|&l| size <= l)
        .unwrap_or(CLASSES - 1)
}

fn counts(ptr: *const u8, size: usize) -> &'static Counts {
    &COUNTS[usize::from(in_psram(ptr as usize))][class(size)]
}

fn added(ptr: *const u8, size: usize) {
    #[cfg(feature = "count-allocs")]
    watched_added(ptr);
    let c = counts(ptr, size);
    c.calls.fetch_add(1, Relaxed);
    let live = c.live.fetch_add(size, Relaxed) + size;
    c.peak.fetch_max(live, Relaxed);
}

/// The FreeRTOS task whose allocations are counted apart, or null.
#[cfg(feature = "count-allocs")]
static WATCHED: AtomicPtr<sys::tskTaskControlBlock> = AtomicPtr::new(core::ptr::null_mut());

/// The watched task's allocations since [`watch`], internal and PSRAM.
#[cfg(feature = "count-allocs")]
static WATCHED_CALLS: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];

/// Counts an allocation made by the watched task: one atomic load and compare per allocation.
#[cfg(feature = "count-allocs")]
fn watched_added(ptr: *const u8) {
    // SAFETY: `xTaskGetCurrentTaskHandle` has no preconditions and does not allocate.
    let me = unsafe { sys::xTaskGetCurrentTaskHandle() };
    if WATCHED.load(Relaxed) == me {
        WATCHED_CALLS[usize::from(in_psram(ptr as usize))].fetch_add(1, Relaxed);
    }
}

/// Counts the calling task's allocations apart from now until [`unwatch`]. One task at a
/// time: the caller holds a lock that makes it so.
#[cfg(feature = "count-allocs")]
pub fn watch() {
    for c in &WATCHED_CALLS {
        c.store(0, Relaxed);
    }
    // SAFETY: `xTaskGetCurrentTaskHandle` has no preconditions.
    WATCHED.store(unsafe { sys::xTaskGetCurrentTaskHandle() }, Relaxed);
}

/// Stops the watch and returns the watched task's allocations, internal and PSRAM.
#[cfg(feature = "count-allocs")]
pub fn unwatch() -> [usize; 2] {
    WATCHED.store(core::ptr::null_mut(), Relaxed);
    WATCHED_CALLS.each_ref().map(|c| c.load(Relaxed))
}

fn removed(ptr: *const u8, size: usize) {
    counts(ptr, size).live.fetch_sub(size, Relaxed);
}

// SAFETY: every call is forwarded to `System`, which upholds `GlobalAlloc`'s contract for the
// same layout and pointer; the counting only reads the pointer's address.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's layout is valid for `System`.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            added(ptr, layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's layout is valid for `System`.
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            added(ptr, layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        removed(ptr, layout.size());
        // SAFETY: `ptr` came from this allocator with `layout`, as the caller promises.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: `ptr` and `layout` are the caller's, and `new_size` is valid for the layout's
        // alignment, as `realloc` requires.
        let new = unsafe { System.realloc(ptr, layout, new_size) };
        if !new.is_null() {
            removed(ptr, layout.size());
            added(new, new_size);
        }
        new
    }
}

/// The allocations since the last reset, in internal memory and in PSRAM. The difference of two
/// calls is the allocations made between them by every thread.
pub fn calls() -> [usize; 2] {
    COUNTS
        .each_ref()
        .map(|row| row.iter().map(|c| c.calls.load(Relaxed)).sum())
}

/// Starts a phase now: its calls and peaks count from here.
pub fn reset() {
    for c in COUNTS.iter().flatten() {
        c.calls.store(0, Relaxed);
        c.peak.store(c.live.load(Relaxed), Relaxed);
    }
}

/// Logs the phase that ends here, with the heap's lowest in it, and starts the next.
#[cfg(feature = "bench")]
pub fn mark(phase: &str) {
    log_allocs(phase);
    heap::phase(phase);
    reset();
}

/// Logs the allocations of the phase that ends here, as `mark` does, but no heap line.
pub fn log_allocs(phase: &str) {
    // Copied first: logging allocates.
    let mut seen = [[(0usize, 0usize, 0usize); CLASSES]; 2];
    for (row, counts) in seen.iter_mut().zip(&COUNTS) {
        for (cell, c) in row.iter_mut().zip(counts) {
            *cell = (
                c.calls.load(Relaxed),
                c.live.load(Relaxed),
                c.peak.load(Relaxed),
            );
        }
    }
    for (region, row) in REGIONS.iter().zip(&seen) {
        let calls: usize = row.iter().map(|c| c.0).sum();
        let live: usize = row.iter().map(|c| c.1).sum();
        let peak: usize = row.iter().map(|c| c.2).sum();
        let by_class: Vec<String> = NAMES
            .iter()
            .zip(row)
            .filter(|(_, c)| c.0 > 0 || c.1 > 0)
            .map(|(name, (calls, live, peak))| format!("{name} {calls}/{live}/{peak}"))
            .collect();
        log::info!(
            "allocs [{phase}]: {region} {calls} calls, live {live}, class peaks sum {peak}; \
             calls/live/peak by class: {}",
            by_class.join(", ")
        );
    }
}

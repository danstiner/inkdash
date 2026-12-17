//! Sending batches of log lines allocates nothing once the feed is made: the session's own copy
//! of each frame for the socket is all a batch costs.
//!
//! The count is per thread, so a neighbouring test or the harness is not counted.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::time::Instant;

use link::{Feed, Mode};
use protocol::{FromDevice, Logged, Read, decode};

mod kept;

use kept::{Kept, store};

thread_local! {
    // Per thread, so that a neighbouring test, or the harness, is not counted. A `const`
    // `Cell` needs no registration and no destructor, so reading it allocates nothing.
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

fn calls() -> usize {
    CALLS.try_with(Cell::get).unwrap_or(0)
}

fn count() {
    let _ = CALLS.try_with(|c| c.set(c.get() + 1));
}

struct Counting;

// SAFETY: every method forwards to `System` with the same arguments, so `System`'s
// guarantees hold unchanged; the only addition is a relaxed counter bump.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn sending_batches_allocates_nothing() {
    // The counter is live: a plain allocation moves it.
    let probe = calls();
    drop(black_box(Box::new(1_u8)));
    assert!(calls() > probe);

    let lines = 2000;
    let shared = store(200_000, lines);
    let mut feed = Feed::new(Kept(shared.clone()), Mode::Eager);
    let now = Instant::now();
    feed.begin();
    // The standard mutex makes its lock on first use.
    drop(black_box(shared.lock()));

    let before = calls();
    let mut sent = 0;
    let mut batches = 0;
    while let Some(frame) = black_box(&mut feed).next(black_box(true), now) {
        let Ok(Read::Message(FromDevice::Log(log))) = decode::<FromDevice>(frame) else {
            panic!("not a log");
        };
        sent += log.records().count() as u32;
        let (store, next) = (log.store, log.first + log.records().count() as u32);
        feed.logged(Logged { store, next });
        batches += 1;
    }
    let allocations = calls() - before;

    assert_eq!(sent, lines);
    assert!(batches > 20, "{batches} batches");
    assert_eq!(allocations, 0, "{batches} batches allocated");
}

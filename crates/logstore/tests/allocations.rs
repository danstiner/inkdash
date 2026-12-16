//! Opening, pushing, batching and acknowledging allocate nothing.
//!
//! The count is per thread, so a neighbouring test or the harness is not counted.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use logstore::{MIN_BYTES, Store};

const ID: u32 = 7;

thread_local! {
    // A `const` `Cell` needs no registration and no destructor, so reading it allocates nothing.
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
// guarantees hold unchanged; the only addition is a counter bump.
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
fn opening_pushing_reading_and_acknowledging_allocate_nothing() {
    let mut bytes = vec![0xA5; 4 * MIN_BYTES];
    let long = "y".repeat(500);
    let mut out = [0; 4000];

    let mut reported = 0usize;
    let before = calls();
    let (mut store, _) = Store::open_with(&mut bytes, ID, &mut |r| reported += r.len());
    let mut from = 0;
    for n in 0..5_000u32 {
        // Short, long and cut texts, enough to wrap and to drop many times over.
        let text = if n % 7 == 0 {
            &long[..]
        } else {
            "an ordinary line of a log"
        };
        store.push_with((n % 5) as u8, text, text.len(), &mut |r| {
            reported += r.len()
        });
        if n % 50 == 49 {
            let batch =
                store.batch_with(Some(store.id()), from, 1000, &mut |r| reported += r.len());
            assert!(batch.encode_into(&mut out).is_some());
            assert!(batch.lines().count() as u32 == batch.len());
            from = batch.next();
            if n % 250 == 249 {
                store.acknowledge_with(store.id(), from, &mut |r| reported += r.len());
            }
        }
    }
    let after = calls();

    assert_eq!(after - before, 0, "the store allocated");
    assert!(reported > 0, "the writes were reported");
    assert!(store.lost() > 0, "the test should have wrapped and dropped");
}

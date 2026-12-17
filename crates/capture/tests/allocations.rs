//! Coding a frame allocates nothing.
//!
//! The count is per thread, so a neighbouring test or the harness is not counted.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use capture::{Encoder, screen_row};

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
fn coding_a_frame_allocates_nothing() {
    let words: Vec<u16> = (0..4 * 3000u32)
        .map(|i| {
            if i % 50 < 30 {
                0xFFFF
            } else {
                i.wrapping_mul(2654435761) as u16
            }
        })
        .collect();
    let mut piece = [0u8; 4000];
    let mut row = [0u8; 8];
    let mut coded = 0;

    let before = calls();
    let mut e = Encoder::new(&mut piece);
    for row_words in words.chunks(4) {
        screen_row(row_words, true, &mut row);
        e.push(&row, |p| -> Result<(), ()> {
            coded += p.len();
            Ok(())
        })
        .unwrap();
    }
    let totals = e
        .finish(|p| -> Result<(), ()> {
            coded += p.len();
            Ok(())
        })
        .unwrap();
    assert_eq!(calls(), before, "the encoder allocated");

    assert!(coded > 0 && totals.bytes == words.len() * 2);
    assert_ne!(totals.hash, 0);
}

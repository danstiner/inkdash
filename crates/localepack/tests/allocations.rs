//! Reading a pack allocates nothing: it runs on the device with no room to spare.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use localepack::*;

struct Counting;

thread_local!(static COUNT: Cell<usize> = const { Cell::new(0) });

// SAFETY: forwards every call to the system allocator, counting allocations on this thread.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        COUNT.with(|c| c.set(c.get() + 1));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static A: Counting = Counting;

#[test]
fn reading_allocates_nothing() {
    let font = Font {
        role: "sans",
        weight: 400,
        bytes: b"abcde",
    };
    let bytes = pack("en", "v1", &[font], &[Some("Offline"), None]).unwrap();
    let before = COUNT.with(Cell::get);
    let _ = peek(&bytes).unwrap();
    let pack = parse::<sha2::Sha256>(&bytes).unwrap();
    assert!(pack.font("sans", 400).is_some());
    let strings = pack.strings().unwrap();
    assert_eq!(strings.get(0), Some("Offline"));
    assert_eq!(strings.get(1), None);
    assert_eq!(pack.entries().count(), 2);
    assert_eq!(COUNT.with(Cell::get), before);
    // Bad input is an error without allocating too.
    let mut bad = bytes.clone();
    bad[100] ^= 1;
    let before = COUNT.with(Cell::get);
    assert!(parse::<sha2::Sha256>(&bad).is_err());
    assert_eq!(COUNT.with(Cell::get), before);
}

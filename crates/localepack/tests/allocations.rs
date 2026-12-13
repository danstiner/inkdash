//! Reading a pack allocates nothing: it runs on the device with no room to spare.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use localepack::*;
use sha2::{Digest, Sha256};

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
    let parsed = parse(&bytes).unwrap();
    assert!(parsed.font("sans", 400).is_some());
    let strings = parsed.strings().unwrap();
    assert_eq!(strings.get(0), Some("Offline"));
    assert_eq!(strings.get(1), None);
    assert_eq!(parsed.entries().count(), 2);
    assert_eq!(COUNT.with(Cell::get), before);
    // Bad input is an error without allocating too, however far past the hash it fails.
    let rehash = |b: &mut [u8]| {
        let digest = Sha256::digest(&b[BODY..]);
        b[4..BODY].copy_from_slice(&digest);
    };
    let entry = |n: usize| HEADER + ENTRY * n;
    let mut cases = Vec::new();
    let mut bad = bytes.clone();
    bad[100] ^= 1;
    cases.push(bad);
    let mut bad = bytes.clone();
    bad[entry(0) + 12] = 0xff;
    cases.push(bad);
    let mut bad = bytes.clone();
    bad[entry(1) + 8..entry(1) + 12].fill(0xff);
    cases.push(bad);
    let mut bad = bytes.clone();
    bad[entry(0) + 8..entry(0) + 12].fill(0);
    cases.push(bad);
    let mut bad = bytes.clone();
    bad[entry(0) + 4..entry(0) + 8].fill(0);
    cases.push(bad);
    let mut bad = bytes.clone();
    bad[40] = 2;
    bad[44..84].fill(0xff);
    cases.push(bad);
    // A bad strings table.
    let mut bad = bytes.clone();
    let at = u32::from_le_bytes(bad[entry(1) + 4..entry(1) + 8].try_into().unwrap()) as usize;
    bad[at..at + 4].fill(0xff);
    cases.push(bad);
    let mut bad = bytes.clone();
    bad[at + 4..at + 8].fill(0);
    bad[at + 8..at + 12].copy_from_slice(&1u32.to_le_bytes());
    cases.push(bad);
    // A duplicate font.
    let two = [
        Font {
            role: "sans",
            weight: 400,
            bytes: b"a",
        },
        Font {
            role: "sans",
            weight: 700,
            bytes: b"b",
        },
    ];
    let mut bad = pack("en", "v1", &two, &[]).unwrap();
    bad[entry(1) + 2..entry(1) + 4].copy_from_slice(&400u16.to_le_bytes());
    cases.push(bad);
    // The first is a flipped bit the hash catches; the rest are rehashed to get past it.
    for bad in &mut cases[1..] {
        rehash(bad);
    }
    let before = COUNT.with(Cell::get);
    for bad in &cases {
        assert!(parse(bad).is_err());
    }
    assert_eq!(COUNT.with(Cell::get), before);
}

//! Opening, finding, writing and reading allocate nothing.
//!
//! The count is per thread, so a neighbouring test or the harness is not counted.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use cache::{Cache, Flash, Kind, SECTOR, Step};

thread_local! {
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
static A: Counting = Counting;

struct Ram(Vec<u8>);

impl Flash for Ram {
    type Error = ();

    fn len(&self) -> usize {
        self.0.len()
    }

    fn erase(&mut self, offset: usize) -> Result<(), ()> {
        self.0[offset..offset + SECTOR].fill(0xFF);
        Ok(())
    }

    fn write(&mut self, offset: usize, bytes: &[u8]) -> Result<(), ()> {
        self.0[offset..offset + bytes.len()].copy_from_slice(bytes);
        Ok(())
    }

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), ()> {
        buf.copy_from_slice(&self.0[offset..offset + buf.len()]);
        Ok(())
    }
}

#[test]
fn opening_writing_finding_and_reading_allocate_nothing() {
    let mut flash = Ram(vec![0xFF; 12 * 1024 * 1024]);
    let body = vec![7u8; 20_000];
    let mut out = vec![0u8; Kind::Photo.capacity()];
    let before = calls();
    let mut cache = Cache::open(&mut flash).unwrap();
    // Enough writes to fill the recipes and give the oldest way, and to rewrite a key.
    for key in 0..40 {
        let mut w = cache.begin(Kind::Recipe, key, 1, &body, None).unwrap();
        while cache.step(&mut flash, &mut w, &body).unwrap() == Step::More {}
    }
    let mut w = cache.begin(Kind::Photo, 1, 1, &body, None).unwrap();
    while cache.step(&mut flash, &mut w, &body).unwrap() == Step::More {}
    assert!(cache.find(Kind::Recipe, 39).is_some());
    assert_eq!(
        cache.read(&mut flash, Kind::Recipe, 39, &mut out),
        Ok(Some(20_000))
    );
    assert_eq!(cache.read(&mut flash, Kind::Recipe, 0, &mut out), Ok(None));
    assert_eq!(calls(), before);
}

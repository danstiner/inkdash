//! A press and its release allocate nothing once the scheduler has run one.
//!
//! This binary holds one test: a counting allocator is global, so a second test running
//! beside it would be counted too.

use std::alloc::{GlobalAlloc, Layout, System};
use std::convert::Infallible;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Duration;

use render::{ControlBox, Controller, E1003, Frame, Look, Rect, Scheduler, Waveform};

static CALLS: AtomicUsize = AtomicUsize::new(0);

struct Counting;

// SAFETY: every method forwards to `System` with the same arguments, so `System`'s
// guarantees hold unchanged; the only addition is a relaxed counter bump.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        CALLS.fetch_add(1, Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        CALLS.fetch_add(1, Relaxed);
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        CALLS.fetch_add(1, Relaxed);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// A controller that does nothing but let time pass: a waveform takes 100 ms.
struct Idle {
    now: Duration,
    until: Duration,
}

impl Controller for Idle {
    type Error = Infallible;

    fn now(&self) -> Duration {
        self.now
    }

    fn busy(&mut self) -> bool {
        self.now < self.until
    }

    fn wait(&mut self) -> Result<(), Infallible> {
        self.now = self.now.max(self.until);
        Ok(())
    }

    fn load(&mut self, _: Rect, _: Rect, _: &[u16]) -> Result<(), Infallible> {
        Ok(())
    }

    fn show(&mut self, _: Rect, _: Waveform) -> Result<(), Infallible> {
        self.until = self.now + Duration::from_millis(100);
        Ok(())
    }

    fn fast_table(&mut self, _: bool) -> Result<(), Infallible> {
        Ok(())
    }
}

#[test]
fn a_press_and_its_release_allocate_nothing() {
    let drawn = Rect::new(100, 100, 200, 80);
    let boxes = ControlBox {
        drawn,
        tap: Rect::new(84, 84, 232, 112),
    };
    let area = drawn.aligned(&E1003);
    let look = Look {
        area,
        release: Waveform::Du,
    };
    let (shown, pressed) = (Frame::new(E1003), Frame::filled(E1003, 0));
    let (shown, pressed) = (&shown.levels, &pressed.levels);
    let mut s = Scheduler::new(E1003);
    s.set_controls(&[boxes], |_| Some(look));
    let mut c = Idle {
        now: Duration::ZERO,
        until: Duration::ZERO,
    };
    let mut timings = Vec::with_capacity(128);
    let mut press = |s: &mut Scheduler, c: &mut Idle| {
        s.touch((200, 140), c.now);
        for _ in 0..4 {
            while s.step(c, shown, pressed).unwrap() {}
            c.wait().unwrap();
        }
        s.lift(c.now);
        for _ in 0..4 {
            while s.step(c, shown, pressed).unwrap() {}
            c.wait().unwrap();
        }
        timings.clear();
        s.drain_timings(&mut timings);
    };
    // Every press after the first, however many, takes nothing from the allocator.
    for _ in 0..1 {
        press(&mut s, &mut c);
    }
    assert!(s.settled());
    let before = CALLS.load(Relaxed);
    for _ in 0..50 {
        press(&mut s, &mut c);
    }
    assert_eq!(CALLS.load(Relaxed) - before, 0);
}

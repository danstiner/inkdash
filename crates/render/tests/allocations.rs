//! Once warmed up, the scheduler allocates nothing for a page turn, a change, a page's looks, a
//! press or a release. The renderer's other stages (Slint, the pipeline's area lists) are not
//! counted here: only the scheduler is.
//!
//! The counting allocator is global, so the tests take turns.

use std::alloc::{GlobalAlloc, Layout, System};
use std::convert::Infallible;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Duration;

use render::{ControlBox, Controller, E1003, Frame, Look, Rect, Scheduler, Update, Waveform};

static CALLS: AtomicUsize = AtomicUsize::new(0);
static TURN: Mutex<()> = Mutex::new(());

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
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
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

fn control(x: u16, y: u16) -> (ControlBox, Look) {
    let drawn = Rect::new(x, y, 200, 80);
    let tap = Rect::new(x - 16, y - 16, 232, 112);
    let look = Look {
        area: drawn.aligned(&E1003),
        release: Waveform::Du,
    };
    (ControlBox { drawn, tap }, look)
}

/// Runs the controller until nothing is left to send.
fn settle(s: &mut Scheduler, c: &mut Idle, shown: &[u16], pressed: &[u16]) {
    while !s.settled() {
        while s.step(c, shown, pressed).unwrap() {}
        c.wait().unwrap();
    }
}

#[test]
fn a_page_turn_a_change_and_a_page_of_looks_allocate_nothing() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let (shown, pressed) = (Frame::new(E1003), Frame::filled(E1003, 0));
    let (shown, pressed) = (&shown.levels, &pressed.levels);
    // Two pages of 40 controls each, side by side on a grid, no two overlapping.
    let page = |dx: u16| -> Vec<(ControlBox, Look)> {
        (0..40)
            .map(|i| control(100 + dx + i % 4 * 300, 40 + i / 4 * 120))
            .collect()
    };
    let (a, b) = (page(0), page(50));
    let boxes = |p: &[(ControlBox, Look)]| p.iter().map(|c| c.0).collect::<Vec<_>>();
    let (boxes_a, boxes_b) = (boxes(&a), boxes(&b));
    let looks = |p: &[(ControlBox, Look)]| p.iter().map(|c| c.1).collect::<Vec<_>>();
    let (looks_a, looks_b) = (looks(&a), looks(&b));
    let mut s = Scheduler::new(E1003);
    let mut c = Idle {
        now: Duration::ZERO,
        until: Duration::ZERO,
    };
    let small = |n: u16| Update {
        area: Rect::new(8 + n * 16, 8, 8, 8).aligned(&E1003),
        waveform: Waveform::Du,
        clear_ghost: n.is_multiple_of(2),
    };
    let screen = || Update {
        area: E1003.screen(),
        waveform: Waveform::Gc16,
        clear_ghost: false,
    };
    let round = |s: &mut Scheduler, c: &mut Idle| {
        // A page turn: the whole screen, then the other page's controls and looks.
        s.update(screen());
        s.set_controls(&boxes_b, |b| {
            boxes_b.iter().position(|x| x == b).map(|i| looks_b[i])
        });
        settle(s, c, shown, pressed);
        // A small change, and many of them in one step: more than the queue holds.
        for n in 0..200 {
            s.update(small(n % 60));
        }
        s.set_controls(&boxes_b, |b| {
            boxes_b.iter().position(|x| x == b).map(|i| looks_b[i])
        });
        settle(s, c, shown, pressed);
        // Back, and a press and release on the new page.
        s.update(screen());
        s.set_controls(&boxes_a, |b| {
            boxes_a.iter().position(|x| x == b).map(|i| looks_a[i])
        });
        settle(s, c, shown, pressed);
        s.touch((200, 80), c.now);
        for _ in 0..4 {
            while s.step(c, shown, pressed).unwrap() {}
            c.wait().unwrap();
        }
        s.lift(c.now);
        settle(s, c, shown, pressed);
    };
    for _ in 0..2 {
        round(&mut s, &mut c);
    }
    let before = CALLS.load(Relaxed);
    for _ in 0..5 {
        round(&mut s, &mut c);
    }
    assert_eq!(CALLS.load(Relaxed) - before, 0);
}

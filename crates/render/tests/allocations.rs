//! Nothing of ours allocates after start: a redraw, a small change, a page's looks and a press.
//!
//! This binary holds one test, and runs it on the main thread: a counting allocator is global,
//! so a second test running beside it would be counted too.
//!
//! Slint allocates too, and the allocator alone cannot tell its calls from ours. `render` marks
//! each call it makes into Slint, and each call Slint makes back into it, with `in_slint`, so
//! the allocator counts the two apart.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Duration;

use render::{ControlBox, Controller, E1003, LookStore, Pipeline, Rect, Scheduler, Update};
use render::{Waveform, Zones, in_slint};

static OURS: AtomicUsize = AtomicUsize::new(0);
static SLINT: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}

fn count() {
    if COUNTING.try_with(Cell::get).unwrap_or(false) {
        let which = if in_slint() { &SLINT } else { &OURS };
        which.fetch_add(1, Relaxed);
    }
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

slint::slint! {
    #[edition = "1.19"]
    export component Page inherits Window {
        background: wash ? rgb(200, 200, 200) : white;
        width: 1872px;
        height: 1404px;
        in property <bool> lit;
        in property <bool> wash;
        Rectangle { x: 884px; y: 100px; width: 40px; height: 40px; background: lit ? black : white; }
        Rectangle { x: 1000px; y: 300px; width: 64px; height: 64px; background: rgb(110, 110, 110); }
        Rectangle {
            x: 400px; y: 800px; width: 104px; height: 104px;
            border-radius: 52px; border-width: 4px; border-color: black;
            background: pad.pressed ? black : white;
            pad := TouchArea {}
        }
        Rectangle {
            x: 600px; y: 800px; width: 104px; height: 104px;
            background: other.pressed ? black : white;
            other := TouchArea {}
        }
    }
}

/// A controller that does nothing, on a clock that runs only when asked.
struct Idle {
    clock: Duration,
    busy_until: Duration,
    shows: usize,
}

impl Controller for Idle {
    type Error = ();

    fn now(&self) -> Duration {
        self.clock
    }

    fn busy(&mut self) -> bool {
        self.clock < self.busy_until
    }

    fn wait(&mut self) -> Result<(), ()> {
        self.clock = self.clock.max(self.busy_until);
        Ok(())
    }

    fn load(&mut self, _: Rect, levels: &[u16]) -> Result<(), ()> {
        black_box(levels.len());
        self.busy_until = self.clock + Duration::from_millis(5);
        Ok(())
    }

    fn show(&mut self, _: Rect, waveform: Waveform) -> Result<(), ()> {
        black_box(waveform);
        self.shows += 1;
        self.busy_until = self.clock + Duration::from_millis(200);
        Ok(())
    }

    fn fast_table(&mut self, on: bool) -> Result<(), ()> {
        black_box(on);
        self.busy_until = self.clock + Duration::from_millis(20);
        Ok(())
    }
}

const PAD: ControlBox = ControlBox {
    drawn: Rect::new(400, 800, 104, 104),
    tap: Rect::new(380, 780, 144, 144),
};
const OTHER: ControlBox = ControlBox {
    drawn: Rect::new(600, 800, 104, 104),
    tap: Rect::new(580, 780, 144, 144),
};

struct Rig {
    pipe: Pipeline<Page>,
    sched: Scheduler,
    panel: Idle,
    asked: usize,
}

impl Rig {
    fn step(&mut self) -> Result<bool, ()> {
        black_box(self.sched.step(&mut self.panel, &self.pipe.shown().levels))
    }

    /// Steps until the scheduler is settled.
    fn settle(&mut self) {
        for _ in 0..10_000 {
            let did = self.step();
            if self.sched.settled() {
                return;
            }
            if did == Ok(false) {
                self.panel.clock = self.panel.clock.max(self.panel.busy_until);
            }
        }
        panic!("never settled");
    }

    fn give(&mut self, updates: &[Update]) {
        for &update in updates {
            self.sched.update(update, &self.pipe.shown().levels);
        }
    }

    fn redraw(&mut self, wash: bool) {
        let updates = self.pipe.redraw(|p| p.set_wash(wash), &Zones::default());
        self.give(black_box(&updates));
        self.prepare();
        self.settle();
    }

    fn advance(&mut self, lit: bool) {
        let updates = self.pipe.advance(|p| p.set_lit(lit), &Zones::default());
        self.give(black_box(&updates));
        self.prepare();
        self.settle();
    }

    fn prepare(&mut self) {
        let boxes = black_box([PAD, OTHER]);
        self.pipe.prepare(&mut self.sched, &boxes, &mut self.asked);
    }

    /// The looks of a page whose controls were not there before.
    fn looks(&mut self) {
        let before = self.asked;
        self.pipe.prepare(&mut self.sched, &[], &mut self.asked);
        self.prepare();
        assert_eq!(self.asked, before + 2);
    }

    /// A press on `PAD`, held, lifted and released.
    fn press(&mut self) {
        let now = self.panel.clock;
        assert_eq!(self.sched.touch((450, 850), now), Some(0));
        let shows = self.panel.shows;
        for _ in 0..4 {
            self.step().unwrap();
            self.panel.clock += Duration::from_millis(50);
        }
        self.sched.lift(self.panel.clock);
        self.settle();
        // The press and its release were shown.
        assert_eq!(self.panel.shows, shows + 2);
        black_box(self.sched.timings().count());
    }
}

type Phase = &'static dyn Fn(&mut Rig);

/// What `work` allocates: ours, and Slint's.
fn allocations(work: impl FnOnce()) -> (usize, usize) {
    let (ours, slint) = (OURS.load(Relaxed), SLINT.load(Relaxed));
    COUNTING.set(true);
    work();
    COUNTING.set(false);
    (OURS.load(Relaxed) - ours, SLINT.load(Relaxed) - slint)
}

fn main() {
    // The counter is live: a plain allocation moves the one that is ours.
    let (ours, _) = allocations(|| drop(black_box(Box::new(1_u8))));
    assert_eq!(ours, 1);

    // Start: everything is made, and the page is on the panel with its looks.
    let pipe = Pipeline::new(E1003, 24, || {
        let page = Page::new().unwrap();
        slint::ComponentHandle::show(&page).unwrap();
        page
    });
    let panel = Idle {
        clock: Duration::ZERO,
        busy_until: Duration::ZERO,
        shows: 0,
    };
    let (sched, asked) = (Scheduler::new(E1003), 0);
    let mut rig = Rig {
        pipe,
        sched,
        panel,
        asked,
    };
    let first = rig.pipe.first(&Zones::default());
    rig.give(&[first]);
    rig.prepare();
    rig.settle();
    // One of each first, so whatever is made on first use is made.
    rig.redraw(true);
    rig.advance(true);
    rig.press();
    rig.looks();
    rig.redraw(false);
    rig.advance(false);

    let phases: [(&str, Phase); 4] = [
        ("a redraw", &|r| r.redraw(true)),
        ("a small change", &|r| r.advance(true)),
        ("a page's looks", &|r| r.looks()),
        ("a press", &|r| r.press()),
    ];
    let mut ours = Vec::new();
    for (name, phase) in phases {
        let (mine, slint) = allocations(|| phase(&mut rig));
        println!("{name}: {mine} ours, {slint} Slint's");
        ours.push((name, mine));
    }

    // The change closure is Slint's: what it allocates is counted as Slint's, not ours.
    let (mine, slint) = allocations(|| {
        let change = |_: &Page| drop(black_box(Box::new(1_u8)));
        black_box(rig.pipe.advance(change, &Zones::default()));
    });
    assert_eq!((mine, slint >= 1), (0, true));

    for (name, mine) in ours {
        assert_eq!(mine, 0, "{name} allocates something of ours");
    }
    // The looks of the page are the ones a press uses, and are in the store.
    let mut store = LookStore::plain();
    assert!(rig.pipe.looks(&[PAD], &mut store)[0].is_some());
}

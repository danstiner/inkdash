//! Hearing frames, and making the report that is sent, allocate nothing once the link is made.
//!
//! This binary holds one test: a counting allocator is global, so a second test running
//! beside it would be counted too.

use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

use link::report::{Facts, REPORT_BYTES, report};
use link::{Change, Link, Status};
use protocol::{
    Clock, Context, DashState, Day, FromDevice, LayoutId, Slot, SlotState, Slots, TimeZone,
    ToDevice, UtcMillis, Widget, encode, encode_into, overview,
};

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

fn context(at: i64) -> Context {
    Context {
        now: UtcMillis(at),
        tz: TimeZone {
            offset_s: 0,
            next: None,
        },
    }
}

fn state(at: i64, tomorrow: i64) -> Vec<u8> {
    let day = |starts| Day {
        starts: UtcMillis(starts),
        weekday: "Tuesday",
        date: "9 December",
    };
    encode(&ToDevice::State(DashState {
        context: context(at),
        layout: LayoutId::OVERVIEW,
        slots: Slots::from(vec![Slot {
            id: overview::TOP_1,
            widget: Widget::Clock(Clock {
                today: day(0),
                tomorrow: day(tomorrow),
            }),
        }]),
        locale: None,
    }))
}

#[test]
fn hearing_frames_allocates_nothing() {
    // The counter is live: a plain allocation moves it.
    let probe = CALLS.load(Relaxed);
    drop(black_box(Box::new(1_u8)));
    assert!(CALLS.load(Relaxed) > probe);

    let first = state(1, 100);
    let second = state(2, 100);
    let third = state(3, 200);
    let heartbeat = encode(&ToDevice::Heartbeat(context(3)));
    let mut link = Link::new(first.len());
    // One byte too many for the buffer.
    let mut long = third.clone();
    long.push(0);
    let t = Instant::now();
    let sha = [7_u8; 32];
    let facts = Facts {
        slot_label: "ota_0",
        state: SlotState::Confirmed,
        elf_sha256: &sha,
        fonts_wanted: 1,
        fonts_found: Some(1),
        fonts_in_use: true,
        fonts_staged: None,
    };
    let mut buf = [0_u8; REPORT_BYTES];

    let before = CALLS.load(Relaxed);
    let mut changed = 0;
    for frame in [&first, &second, &third, &third, &heartbeat, &long, &long] {
        changed += black_box(&mut link)
            .heard(black_box(frame), t)
            .iter()
            .count();
    }
    link.closed(t);
    let lost = black_box(&mut link).tick(black_box(t + link::GRACE));
    let reported = report(black_box(&facts))
        .ok()
        .and_then(|r| encode_into(&FromDevice::Report(r), black_box(&mut buf)).ok());
    let state_seen = link.state().is_some();
    let allocations = CALLS.load(Relaxed) - before;

    // First state: Online + State; same slots with a newer now: nothing; third: State.
    assert_eq!(black_box(changed), 3);
    assert!(lost.contains(Change::Status(Status::Lost)));
    assert!(state_seen);
    assert!(reported.is_some_and(|n| n > 0));
    assert_eq!(
        allocations, 0,
        "hearing frames and the report must not touch the heap"
    );
}

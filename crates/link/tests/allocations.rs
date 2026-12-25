//! Hearing frames, and making the report that is sent, allocate nothing once the link is made.
//!
//! The count is per thread, so a neighbouring test or the harness is not counted.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::time::Instant;

use link::report::{Boot, Facts, REPORT_BYTES, Running, report};
use link::{Change, Link, Outbox, Status};
use protocol::{
    Clock, Context, DashState, Day, FromDevice, Held, LayoutId, Slot, Slots, TimeZone, Timer,
    TimerState, ToDevice, Using, UtcMillis, UtcSeconds, Why, Widget, encode, encode_into, overview,
};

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
        starts: UtcSeconds(starts),
        weekday: "Tuesday",
        date: "9 December",
    };
    let timer = |id, state| Timer {
        id,
        place: id as u8,
        key: 7,
        step: 2,
        state,
    };
    let timers = [
        timer(
            0,
            TimerState::Running {
                ends: UtcSeconds(0),
            },
        ),
        timer(1, TimerState::Paused { left_s: 90 }),
    ];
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
        timers: Some(timers[..].into()),
    }))
}

#[test]
fn hearing_frames_allocates_nothing() {
    // The counter is live: a plain allocation moves it.
    let probe = calls();
    drop(black_box(Box::new(1_u8)));
    assert!(calls() > probe);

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
    let mut buf = [0_u8; REPORT_BYTES];

    let before = calls();
    let mut changed = 0;
    for frame in [&first, &second, &third, &third, &heartbeat, &long, &long] {
        changed += black_box(&mut link)
            .heard(black_box(frame), t)
            .iter()
            .count();
    }
    link.closed(t);
    let lost = black_box(&mut link).tick(black_box(t + link::GRACE));
    // The snapshot's making and its confirmation, then the report from it, encoded.
    let mut running = Running::new(
        black_box("ota_0"),
        black_box(Boot::Unverified),
        black_box(&sha),
    )
    .ok();
    let facts = |running: Running| Facts {
        running,
        locale: Held::Empty,
        using: Using::BuiltIn(Why::NoPack),
        battery: None,
    };
    let reported = running.and_then(|r| {
        encode_into(
            &FromDevice::Report(report(black_box(&facts(r)))),
            black_box(&mut buf),
        )
        .ok()
    });
    // What the session does on each pass: ask, compare with what it sent, send on a difference.
    let made = running.map(|r| report(black_box(&facts(r))));
    let sent = made;
    let again = made.is_some_and(|r| black_box(sent) != Some(r));
    if let Some(r) = running.as_mut() {
        r.confirmed();
    }
    let confirmed = running.map(|r| report(black_box(&facts(r))));
    let differs = made.is_some_and(|r| confirmed != Some(r));
    let state_seen = link.state().is_some();
    let allocations = calls() - before;

    // First state: Time, Online and State; same slots with a newer now: Time; third: Time and
    // State; the same again and the heartbeat: Time each; the two oversize frames: nothing.
    assert_eq!(black_box(changed), 8);
    assert!(lost.contains(Change::Status(Status::Lost)));
    assert!(state_seen);
    assert!(!again && differs);
    assert!(reported.is_some_and(|n| n > 0));
    assert_eq!(
        allocations, 0,
        "hearing frames and the report must not touch the heap"
    );
}

#[test]
fn holding_offers_allocates_nothing() {
    let probe = calls();
    drop(black_box(Box::new(1_u8)));
    assert!(calls() > probe);

    let offer = |n: u8| {
        encode(&ToDevice::Offer(protocol::Offer {
            kind: protocol::Kind::App,
            id: protocol::Id::new([n; 16]),
            size: 9_000,
        }))
    };
    let (first, second) = (offer(1), offer(2));
    let mut link = Link::new(256);
    let t = Instant::now();

    let before = calls();
    link.heard(black_box(&first), t);
    let held = black_box(&link).held();
    // A second one drops the first. The warning is the logger's, and none is set here.
    link.heard(black_box(&second), t);
    let dropped = black_box(&mut link).take_conflict();
    link.heard(black_box(&first), t);
    black_box(&mut link).release();
    let after = black_box(&link).held();
    let allocations = calls() - before;

    assert_eq!(held.map(|o| o.id), Some(protocol::Id::new([1; 16])));
    assert_eq!(dropped.map(|o| o.id), Some(protocol::Id::new([1; 16])));
    assert!(after.is_none());
    assert_eq!(allocations, 0, "holding an offer must not touch the heap");
}

#[test]
fn acts_answers_and_bulk_messages_allocate_nothing() {
    let probe = calls();
    drop(black_box(Box::new(1_u8)));
    assert!(calls() > probe);

    let acted = encode(&ToDevice::Acted(protocol::Acted {
        seq: 3,
        result: protocol::ActResult::Done,
    }));
    let soup = encode(&ToDevice::Recipe(protocol::cooking::Recipe {
        id: protocol::cooking::RecipeId([4; 16]),
        hash: 3,
        name: "Soup",
        meta: "4 servings",
        ingredients: [].as_slice().into(),
        steps: [].as_slice().into(),
        more: 0,
    }));
    let mut link = Link::new(256).with_bulk(soup.len());
    let outbox = Outbox::new();
    let act = |seq| protocol::Act {
        seq,
        action: protocol::Action::Recipe {
            id: protocol::cooking::RecipeId([4; 16]),
            held: Some(2),
        },
    };
    let t = Instant::now();

    let before = calls();
    let mut served = 0;
    for round in 0..3 {
        for seq in 0..8 {
            let expires = t + std::time::Duration::from_secs(9);
            assert!(black_box(&outbox).put(black_box(act(round * 8 + seq)), expires));
        }
        black_box(&outbox).serve(t, |frame| {
            served += black_box(frame).len().min(1);
            true
        });
    }
    let answered = black_box(&mut link)
        .heard(black_box(&acted), t)
        .iter()
        .count();
    let bulk = black_box(&mut link)
        .heard(black_box(&soup), t)
        .iter()
        .count();
    let allocations = calls() - before;

    // The answer also brings the link online.
    assert_eq!((answered, bulk), (2, 1));
    assert_eq!(served, 24);
    assert_eq!(link.bulk(), soup);
    assert_eq!(
        allocations, 0,
        "acts, answers and bulk must not touch the heap"
    );
}

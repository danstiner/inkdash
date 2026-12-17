//! Reading a calendar, and writing one from memory, allocate nothing.
//!
//! The count is per thread, so a neighbouring test or the harness is not counted.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use protocol::calendar::{Calendar, EVENTS_MAX, Event, Events, When};
use protocol::{
    Context, DashState, Date, LayoutId, Read, Slot, Slots, TimeZone, ToDevice, UtcMillis,
    UtcSeconds, Widget, decode, encode, encode_into, overview,
};

thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

fn calls() -> usize {
    CALLS.try_with(Cell::get).unwrap_or(0)
}

struct Counting;

// SAFETY: every method forwards to `System` with the same arguments; the only addition is a
// counter bump.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = CALLS.try_with(|c| c.set(c.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = CALLS.try_with(|c| c.set(c.get() + 1));
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const TITLE: &str = "A meeting with a long title, 40 bytes ok";

fn state<'a>(events: &'a [Event<'a>], counts: [u16; 4]) -> DashState<'a> {
    DashState {
        context: Context {
            now: UtcMillis(1_765_238_400_000),
            tz: TimeZone {
                offset_s: 0,
                next: None,
            },
        },
        layout: LayoutId::OVERVIEW,
        slots: Slots::from(vec![Slot {
            id: overview::MIDDLE_1,
            widget: Widget::Calendar(Calendar {
                date: Date(20_431),
                days: 4,
                event_counts: counts,
                events: Events::from(events),
            }),
        }]),
        locale: None,
    }
}

#[test]
fn reading_and_writing_a_calendar_allocates_nothing() {
    let events: Vec<_> = (0..EVENTS_MAX as i64)
        .map(|i| Event {
            when: When::Timed {
                start: UtcSeconds(1_765_238_400 + i * 60),
                duration_min: 30,
            },
            tentative: i % 2 == 1,
            title: &TITLE[..(i as usize % 40)],
        })
        .collect();
    let sent = state(&events, [EVENTS_MAX as u16, 0, 0, 0]);
    let bytes = encode(&ToDevice::State(sent));
    let mut buf = [0_u8; 8192];

    // The counter is live: a plain allocation moves it.
    let probe = calls();
    drop(std::hint::black_box(Box::new(1_u8)));
    assert!(calls() > probe);

    let before = calls();
    let read = std::hint::black_box(decode::<ToDevice>(std::hint::black_box(&bytes)));
    let mut titles = 0;
    let mut seen = 0;
    let mut counted = 0;
    if let Ok(Read::Message(ToDevice::State(s))) = &read {
        for slot in s.slots.iter() {
            if let Widget::Calendar(c) = slot.widget {
                counted += c
                    .event_counts
                    .iter()
                    .map(|&n| usize::from(n))
                    .sum::<usize>();
                for event in c.events.iter() {
                    titles += event.title.len();
                    seen += 1;
                }
            }
        }
    }
    let mut on_days = 0;
    let mut left_out = 0;
    if let Ok(Read::Message(ToDevice::State(s))) = &read {
        for slot in s.slots.iter() {
            if let Widget::Calendar(c) = slot.widget {
                for i in 0..usize::from(c.days) {
                    on_days += c.day_events(i, s.context.tz).count();
                    left_out += c.left_out(i, s.context.tz);
                }
            }
        }
    }
    let written = match &read {
        Ok(Read::Message(m)) => encode_into(std::hint::black_box(m), &mut buf).unwrap(),
        _ => 0,
    };
    let allocations = calls() - before;
    assert_eq!((seen, counted), (EVENTS_MAX, EVENTS_MAX));
    assert_eq!(titles, (0..EVENTS_MAX).map(|i| i % 40).sum::<usize>());
    // Every event is on the first day, which counts them all, so none is left out.
    assert_eq!((on_days, left_out), (EVENTS_MAX, 0));
    assert_eq!(written, bytes.len());
    assert_eq!(buf[..written], bytes[..]);
    assert_eq!(allocations, 0, "a calendar must not touch the heap");
}

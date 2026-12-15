//! Building the weather view, and writing its numbers into a buffer with room, allocate nothing.
//!
//! The count is per thread, so a neighbouring test or the harness is not counted.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::fmt::Write;

use protocol::weather::{Condition, Date, Day, Forecast, Reading};
use protocol::{Locale, TimeZone, UtcSeconds};
use ui::weather::{changes_at, view};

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
fn the_weather_view_allocates_nothing() {
    let day = |condition, high, low| Day {
        condition,
        high,
        low,
    };
    let date = Date(20_800);
    let now = UtcSeconds(i64::from(date.0) * 86_400 + 12 * 3600);
    let forecast = Forecast {
        date,
        days: [
            day(Some(Condition::Sunny), Some(-3), Some(-12)),
            day(None, Some(7), None),
            day(Some(Condition::Sunny), Some(10), Some(1)),
            Day::EMPTY,
        ],
        current: Some(Reading {
            degrees: 23,
            observed: now,
        }),
    };
    let tz = TimeZone {
        offset_s: 0,
        next: None,
    };
    let mut out = String::with_capacity(256);

    let before = calls();
    let shown = view(&forecast, Some(&Locale::FALLBACK), &tz, now).unwrap();
    let _ = changes_at(&forecast, &tz, now);
    write!(
        out,
        "{}{}{}",
        shown.today.current, shown.today.high, shown.today.low
    )
    .unwrap();
    for row in shown.rows.iter().flatten() {
        write!(out, "{}{}", row.high, row.low).unwrap();
    }
    assert_eq!(calls(), before);
    assert_eq!(out, "23°\u{2212}3°\u{2212}12°7°\u{2014}10°1°");
}

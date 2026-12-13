//! Building the weather view, and writing its numbers into a buffer with room, allocate nothing.
//!
//! The count is per thread, so a neighbouring test or the harness is not counted.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::fmt::Write;

use protocol::weather::{Condition, Date, Day, Days, Forecast, Reading};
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
    let days = [
        Day {
            condition: Some(Condition::Sunny),
            high: Some(-3),
            low: Some(-12),
        },
        Day {
            condition: None,
            high: Some(7),
            low: None,
        },
        Day {
            condition: Some(Condition::Sunny),
            high: Some(10),
            low: Some(1),
        },
    ];
    let forecast = Forecast {
        as_of: UtcSeconds(1_800_000_000),
        date: Date(20_800),
        days: Days::new(&days).unwrap(),
        current: Some(Reading {
            degrees: 23,
            observed: UtcSeconds(i64::from(20_800) * 86_400 + 12 * 3600),
        }),
    };
    let tz = TimeZone {
        offset_s: 0,
        next: None,
    };
    let now = UtcSeconds(i64::from(forecast.date.0) * 86_400 + 12 * 3600);
    let mut locale = Locale::FALLBACK;
    locale.minus = Some("\u{2212}");
    let mut out = String::with_capacity(256);

    let before = calls();
    let shown = view(&forecast, Some(&locale), &tz, now).unwrap();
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

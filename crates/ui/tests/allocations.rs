//! Building the weather view, writing its numbers into a buffer with room, and keeping them
//! in the widget, allocate nothing.
//!
//! The count is per thread, so a neighbouring test or the harness is not counted.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::fmt::Write;

use protocol::weather::{Condition, Date, Day, Forecast, Reading};
use protocol::{Locale, TimeZone, UtcSeconds};
use ui::weather::{changes_at, view};
use ui::weather_widget::Shown;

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
        Day::EMPTY,
    ];
    let forecast = Forecast {
        date: Date(20_800),
        days,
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
    let locale = Locale::FALLBACK;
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

#[test]
fn the_weather_widget_keeps_a_view_without_allocating() {
    let day = |high, low| Day {
        condition: Some(Condition::Rainy),
        high: Some(high),
        low: Some(low),
    };
    let reading = |degrees| {
        Some(Reading {
            degrees,
            observed: UtcSeconds(i64::from(20_800) * 86_400 + 12 * 3600),
        })
    };
    let forecast = |degrees, high| Forecast {
        date: Date(20_800),
        days: [day(high, -2), day(11, -12), day(7, 1), day(104, 86)],
        current: reading(degrees),
    };
    let tz = TimeZone {
        offset_s: 0,
        next: None,
    };
    let now = UtcSeconds(i64::from(20_800) * 86_400 + 12 * 3600);
    let locale = Locale::FALLBACK;
    let (first, same, other) = (forecast(23, 9), forecast(23, 9), forecast(-4, 10));
    let mut shown = Shown::new(560.0, 107.0, 32.0);

    // A first look keeps its texts in the room made at start, so even it needs no more.
    let v = view(&first, Some(&locale), &tz, now).unwrap();
    let before = calls();
    assert!(shown.update(Some(&v)));
    assert_eq!(calls(), before);

    // The same texts again, and a look where only numbers changed.
    let v = view(&same, Some(&locale), &tz, now).unwrap();
    let before = calls();
    assert!(!shown.update(Some(&v)));
    assert_eq!(calls(), before);
    let v = view(&other, Some(&locale), &tz, now).unwrap();
    let before = calls();
    assert!(shown.update(Some(&v)));
    assert_eq!(calls(), before);
}

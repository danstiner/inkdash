//! The forecast widget: its bytes, its limits, and that reading it allocates nothing.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use minicbor::Encoder;
use protocol::weather::{BadDays, Condition, DAYS_MAX, Day, Days, Forecast, LABEL_MAX, UtcSeconds};
use protocol::{
    Context, DashState, LayoutId, Read, Slot, Slots, TimeZone, ToDevice, UtcMillis, Widget, decode,
    encode, overview,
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

const MIDNIGHT: i64 = 1_765_238_400;
const DAY: i64 = 86_400;

fn day(
    n: i64,
    label: &str,
    condition: Option<Condition>,
    high: Option<i16>,
    low: Option<i16>,
) -> Day<'_> {
    Day {
        starts: UtcSeconds(MIDNIGHT + n * DAY),
        label,
        condition,
        high,
        low,
    }
}

fn two_days() -> [Day<'static>; 2] {
    [
        day(0, "Tue", Some(Condition::Sunny), None, Some(-3)),
        day(1, "Wed", None, Some(12), Some(4)),
    ]
}

fn forecast<'a>(days: &'a [Day<'a>]) -> Forecast<'a> {
    Forecast {
        as_of: UtcSeconds(MIDNIGHT + 3600),
        days: Days::new(days).unwrap(),
    }
}

fn state<'a>(widget: Widget<'a>) -> DashState<'a> {
    DashState {
        context: Context {
            now: UtcMillis(MIDNIGHT * 1000),
            tz: TimeZone {
                offset_s: 0,
                next: None,
            },
        },
        layout: LayoutId::OVERVIEW,
        slots: Slots::from(vec![Slot {
            id: overview::TOP_2,
            widget,
        }]),
        locale: None,
    }
}

/// A forecast's bytes, with the days `days` writes as an array of `n`.
fn forecast_bytes(n: u64, days: impl FnOnce(&mut Encoder<&mut Vec<u8>>)) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    e.array(2).unwrap().i64(MIDNIGHT + 3600).unwrap();
    e.array(n).unwrap();
    days(&mut e);
    out
}

fn put_day(e: &mut Encoder<&mut Vec<u8>>, n: i64, label: &str, condition: Option<i64>) {
    e.array(5)
        .unwrap()
        .i64(MIDNIGHT + n * DAY)
        .unwrap()
        .str(label)
        .unwrap();
    match condition {
        Some(c) => e.i64(c).unwrap(),
        None => e.null().unwrap(),
    };
    e.i16(10).unwrap().i16(2).unwrap();
}

#[test]
fn a_forecast_round_trips() {
    let days = two_days();
    let sent = state(Widget::Weather(forecast(&days)));
    let bytes = encode(&ToDevice::State(sent.clone()));
    let Ok(Read::Message(ToDevice::State(got))) = decode::<ToDevice>(&bytes) else {
        panic!("not a state");
    };
    assert_eq!(got, sent);
    let Some(Slot {
        widget: Widget::Weather(f),
        ..
    }) = got.slots.iter().next()
    else {
        panic!("not a forecast");
    };
    assert_eq!(f.as_of, UtcSeconds(MIDNIGHT + 3600));
    assert_eq!(f.days.iter().collect::<Vec<_>>(), days);
}

#[test]
fn no_days_is_a_forecast() {
    let f = forecast(&[]);
    let bytes = minicbor::to_vec(Widget::Weather(f)).unwrap();
    assert_eq!(
        minicbor::decode::<Widget>(&bytes).unwrap(),
        Widget::Weather(f)
    );
}

/// `[1, [as_of, [day, day]]]`; a day is `[starts, label, condition, high, low]`, with null
/// for a condition, high or low that is not there.
#[test]
fn the_bytes_are_pinned() {
    let days = two_days();
    let bytes = minicbor::to_vec(Widget::Weather(forecast(&days))).unwrap();
    let want: &[u8] = &[
        0x82, 0x01, // widget: kind 1
        0x82, 0x1a, 0x69, 0x37, 0x74, 0x90, // forecast, as_of
        0x82, // two days
        0x85, 0x1a, 0x69, 0x37, 0x66, 0x80, 0x63, b'T', b'u', b'e', 0x0c, 0xf6, 0x22, 0x85, 0x1a,
        0x69, 0x38, 0xb8, 0x00, 0x63, b'W', b'e', b'd', 0xf6, 0x0c, 0x04,
    ];
    assert_eq!(bytes, want);
}

#[test]
fn a_missing_high_is_null_not_zero() {
    let days = [day(0, "Tue", None, None, Some(0))];
    let bytes = minicbor::to_vec(Widget::Weather(forecast(&days))).unwrap();
    // Condition, high, then a low of zero.
    assert_eq!(bytes[bytes.len() - 3..], [0xf6, 0xf6, 0x00]);
    let Widget::Weather(f) = minicbor::decode(&bytes).unwrap() else {
        panic!("not a forecast");
    };
    let got = f.days.iter().next().unwrap();
    assert_eq!((got.high, got.low), (None, Some(0)));
}

#[test]
fn days_out_of_order_do_not_decode() {
    let days = two_days();
    assert_eq!(
        Days::new(&[days[1], days[0]]).err(),
        Some(BadDays::OutOfOrder)
    );
    assert_eq!(
        Days::new(&[days[0], days[0]]).err(),
        Some(BadDays::OutOfOrder)
    );
    for order in [[1, 0], [0, 0]] {
        let bytes = forecast_bytes(2, |e| {
            for n in order {
                put_day(e, n, "x", None);
            }
        });
        assert!(minicbor::decode::<Forecast>(&bytes).is_err());
    }
    let ok = forecast_bytes(2, |e| {
        put_day(e, 0, "x", None);
        put_day(e, 1, "x", None);
    });
    assert!(minicbor::decode::<Forecast>(&ok).is_ok());
}

#[test]
fn more_than_seven_days_do_not_decode() {
    let many: Vec<Day> = (0..8).map(|n| day(n, "x", None, None, None)).collect();
    assert_eq!(Days::new(&many).err(), Some(BadDays::TooMany));
    let bytes = forecast_bytes(8, |e| (0..8).for_each(|n| put_day(e, n, "x", None)));
    assert!(minicbor::decode::<Forecast>(&bytes).is_err());
    assert!(Days::new(&many[..DAYS_MAX]).is_ok());
}

#[test]
fn a_label_over_the_bound_does_not_decode() {
    let long = "a".repeat(LABEL_MAX + 1);
    let bytes = forecast_bytes(1, |e| put_day(e, 0, &long, None));
    assert!(minicbor::decode::<Forecast>(&bytes).is_err());
    let at_bound = "a".repeat(LABEL_MAX);
    let bytes = forecast_bytes(1, |e| put_day(e, 0, &at_bound, None));
    assert!(minicbor::decode::<Forecast>(&bytes).is_ok());
    let days = [day(0, &long, None, None, None)];
    assert!(minicbor::to_vec(forecast(&days)).is_err());
}

#[test]
fn an_unknown_condition_reads_as_none() {
    let bytes = forecast_bytes(3, |e| {
        put_day(e, 0, "x", Some(14));
        put_day(e, 1, "x", Some(15));
        put_day(e, 2, "x", Some(-1));
    });
    let f = minicbor::decode::<Forecast>(&bytes).unwrap();
    let got: Vec<_> = f.days.iter().map(|d| d.condition).collect();
    assert_eq!(got, [Some(Condition::WindyVariant), None, None]);
}

#[test]
fn every_condition_round_trips() {
    for n in 0..15 {
        let bytes = forecast_bytes(1, |e| put_day(e, 0, "x", Some(n)));
        let f = minicbor::decode::<Forecast>(&bytes).unwrap();
        let c = f.days.iter().next().unwrap().condition.unwrap();
        assert_eq!(c as i64, n);
        assert_eq!(
            minicbor::to_vec(c as u8).unwrap(),
            minicbor::to_vec(n).unwrap()
        );
    }
}

/// A reader that does not know kind 1 (written here as kind 2, which no build knows) skips
/// the body, even one that would not decode, and keeps its place.
#[test]
fn an_older_reader_sees_unknown() {
    let days = two_days();
    let mut bytes = minicbor::to_vec(Widget::Weather(forecast(&days))).unwrap();
    assert_eq!(
        minicbor::decode::<Widget>(&bytes).unwrap(),
        Widget::Weather(forecast(&days))
    );
    bytes[1] = 2;
    assert_eq!(minicbor::decode::<Widget>(&bytes).unwrap(), Widget::Unknown);
    let bad = forecast_bytes(1, |e| put_day(e, 0, &"a".repeat(99), None));
    let mut e = Vec::new();
    let mut enc = Encoder::new(&mut e);
    enc.array(2).unwrap().u8(2).unwrap();
    e.extend_from_slice(&bad);
    assert_eq!(minicbor::decode::<Widget>(&e).unwrap(), Widget::Unknown);
}

#[test]
fn seconds_print_as_utc() {
    assert_eq!(UtcSeconds(0).to_string(), "1970-01-01T00:00:00Z");
    assert_eq!(
        UtcSeconds(1_781_253_777).to_string(),
        "2026-06-12T08:42:57Z"
    );
    assert_eq!(UtcSeconds(-1).to_string(), "1969-12-31T23:59:59Z");
}

#[test]
fn reading_a_forecast_allocates_nothing() {
    let days = two_days();
    let bytes = encode(&ToDevice::State(state(Widget::Weather(forecast(&days)))));
    let before = calls();
    let read = std::hint::black_box(decode::<ToDevice>(std::hint::black_box(&bytes)));
    let mut high = 0;
    if let Ok(Read::Message(ToDevice::State(s))) = &read {
        for slot in s.slots.iter() {
            if let Widget::Weather(f) = slot.widget {
                for d in f.days.iter() {
                    high += i32::from(d.high.unwrap_or(0)) + d.label.len() as i32;
                }
            }
        }
    }
    let allocations = calls() - before;
    assert_eq!(std::hint::black_box(high), 12 + 6);
    assert_eq!(allocations, 0, "a forecast read must not touch the heap");
}

//! The forecast widget: its bytes, its limits, and that reading it allocates nothing.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use minicbor::Encoder;
use protocol::weather::{
    CURRENT_MAX_AGE_S, CURRENT_SKEW_S, Condition, DAYS_MAX, Date, Day, Forecast, Reading,
    UtcSeconds,
};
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
/// 2025-12-09, a Tuesday: the local date at `MIDNIGHT`.
const DATE: Date = Date(20_431);

fn day(condition: Option<Condition>, high: Option<i16>, low: Option<i16>) -> Day {
    Day {
        condition,
        high,
        low,
    }
}

fn two_days() -> [Day; 2] {
    [
        day(Some(Condition::Sunny), None, Some(-3)),
        day(None, Some(12), Some(4)),
    ]
}

/// A forecast of `days`, with the days after them empty.
fn forecast(days: &[Day]) -> Forecast {
    let mut all = [Day::EMPTY; DAYS_MAX];
    all[..days.len()].copy_from_slice(days);
    Forecast {
        date: DATE,
        days: all,
        current: None,
    }
}

fn state(widget: Widget<'_>) -> DashState<'_> {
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
    e.array(2).unwrap();
    e.i32(DATE.0).unwrap();
    e.array(n).unwrap();
    days(&mut e);
    out
}

fn put_day(e: &mut Encoder<&mut Vec<u8>>, condition: Option<i64>) {
    e.array(3).unwrap();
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
    assert_eq!(f.date, DATE);
    assert_eq!(f.days[..2], days);
    assert_eq!(f.days[2..], [Day::EMPTY; 2]);
}

fn reading() -> Reading {
    Reading {
        degrees: -4,
        observed: UtcSeconds(MIDNIGHT + 1800),
    }
}

#[test]
fn a_forecast_round_trips_with_and_without_a_reading() {
    let days = two_days();
    for current in [None, Some(reading())] {
        let sent = state(Widget::Weather(Forecast {
            current,
            ..forecast(&days)
        }));
        let bytes = encode(&ToDevice::State(sent.clone()));
        let Ok(Read::Message(ToDevice::State(got))) = decode::<ToDevice>(&bytes) else {
            panic!("not a state");
        };
        assert_eq!(got, sent);
    }
}

#[test]
fn a_reading_is_pinned_and_a_missing_one_is_left_off() {
    let days = two_days();
    let with = Forecast {
        current: Some(reading()),
        ..forecast(&days)
    };
    let bytes = minicbor::to_vec(with).unwrap();
    // The forecast is three items; the reading is `[-4, observed]`.
    assert_eq!(bytes[0], 0x83);
    assert_eq!(
        bytes[bytes.len() - 7..],
        [0x82, 0x23, 0x1a, 0x69, 0x37, 0x6d, 0x88]
    );
    let without = minicbor::to_vec(forecast(&days)).unwrap();
    // A trailing reading that is not there is left off, not written as null.
    assert_eq!(without[0], 0x82);
}

#[test]
fn a_reading_is_recent_for_two_hours() {
    let r = reading();
    let at = |s| UtcSeconds(r.observed.0 + s);
    assert!(r.is_recent(at(0)));
    assert!(r.is_recent(at(CURRENT_MAX_AGE_S)));
    assert!(!r.is_recent(at(CURRENT_MAX_AGE_S + 1)));
    // A reading a little ahead of the clock is current; one far ahead is not.
    assert!(r.is_recent(at(-60)));
    assert!(r.is_recent(at(-CURRENT_SKEW_S)));
    assert!(!r.is_recent(at(-CURRENT_SKEW_S - 1)));
    assert!(!r.is_recent(at(-3 * 60 * 60)));
    assert!(!r.is_recent(UtcSeconds(i64::MAX)));
    assert!(!r.is_recent(UtcSeconds(i64::MIN)));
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

/// `[1, [date, [day, day]]]`; a day is `[condition, high, low]`, with null for a
/// condition, high or low that is not there, and trailing missing values left off.
#[test]
fn the_bytes_are_pinned() {
    let days = two_days();
    let bytes = minicbor::to_vec(Widget::Weather(forecast(&days))).unwrap();
    let want: &[u8] = &[
        0x82, 0x01, // widget: kind 1
        0x82, 0x19, 0x4f, 0xcf, // forecast, date 20431
        0x82, // two days
        0x83, 0x0c, 0xf6, 0x22, // day 0
        0x83, 0xf6, 0x0c, 0x04, // day 1
    ];
    assert_eq!(bytes, want);
}

#[test]
fn a_missing_high_is_null_not_zero() {
    let days = [day(None, None, Some(0))];
    let bytes = minicbor::to_vec(Widget::Weather(forecast(&days))).unwrap();
    // Condition, high, then a low of zero.
    assert_eq!(bytes[bytes.len() - 3..], [0xf6, 0xf6, 0x00]);
    let Widget::Weather(f) = minicbor::decode(&bytes).unwrap() else {
        panic!("not a forecast");
    };
    let got = f.days[0];
    assert_eq!((got.high, got.low), (None, Some(0)));
}

#[test]
fn trailing_missing_values_are_left_off() {
    let tail = |d: Day| {
        let bytes = minicbor::to_vec(d).unwrap();
        let back: Day = minicbor::decode(&bytes).unwrap();
        assert_eq!(back, d);
        bytes
    };
    // A high and no low: `[condition, high]`.
    let high_only = tail(day(Some(Condition::Sunny), Some(12), None));
    assert_eq!(high_only, [0x82, 0x0c, 0x0c]);
    // Neither: `[condition]`.
    let neither = tail(day(Some(Condition::Sunny), None, None));
    assert_eq!(neither, [0x81, 0x0c]);
}

/// A day with nothing known is empty: it keeps its place in the array.
#[test]
fn an_empty_day_is_an_empty_array() {
    assert_eq!(minicbor::to_vec(Day::EMPTY).unwrap(), [0x80]);
}

/// A forecast's first bytes: two items, then `date`; the days follow.
const HEAD: &str = "82 194fcf";

fn hex(s: &str) -> Vec<u8> {
    let s: String = s.split_whitespace().collect();
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

/// Encodes `f`, checks the bytes are `HEAD` and `days`, and that they decode back to `f`.
fn pin(f: Forecast, days: &str) {
    let bytes = minicbor::to_vec(f).unwrap();
    assert_eq!(bytes, hex(&format!("{HEAD} {days}")));
    assert_eq!(minicbor::decode::<Forecast>(&bytes).unwrap(), f);
}

fn four_days() -> [Day; 4] {
    [
        day(Some(Condition::Sunny), Some(12), Some(4)),
        day(Some(Condition::Rainy), Some(8), Some(2)),
        day(Some(Condition::Snowy), Some(1), Some(-3)),
        day(Some(Condition::Cloudy), Some(3), Some(0)),
    ]
}

#[test]
fn four_days_are_pinned() {
    pin(
        forecast(&four_days()),
        "84 83 0c 0c 04  83 09 08 02  83 0a 01 22  83 01 03 00",
    );
}

#[test]
fn two_days_are_a_two_element_array() {
    pin(forecast(&four_days()[..2]), "82 83 0c 0c 04  83 09 08 02");
}

#[test]
fn an_empty_day_in_the_middle_keeps_its_place() {
    let d = four_days();
    pin(
        forecast(&[d[0], Day::EMPTY, d[2]]),
        "83 83 0c 0c 04  80  83 0a 01 22",
    );
}

#[test]
fn a_day_with_only_a_condition_is_pinned() {
    pin(
        forecast(&[day(Some(Condition::Fog), None, None)]),
        "81 81 03",
    );
}

#[test]
fn trailing_empty_days_are_left_off() {
    let d = four_days();
    let f = forecast(&[d[0], d[1], Day::EMPTY, Day::EMPTY]);
    assert_eq!(f.days.len(), DAYS_MAX);
    pin(f, "82 83 0c 0c 04  83 09 08 02");
}

#[test]
fn all_empty_days_are_an_empty_array() {
    pin(forecast(&[]), "80");
}

#[test]
fn a_forecast_with_days_round_trips() {
    let f = Forecast {
        current: Some(reading()),
        ..forecast(&four_days())
    };
    let bytes = minicbor::to_vec(f).unwrap();
    assert_eq!(minicbor::decode::<Forecast>(&bytes).unwrap(), f);
}

/// 1970-01-01 was a Thursday; 0 is Monday, as in `Locale::weekdays`.
#[test]
fn the_weekday_follows_the_date() {
    assert_eq!(Date(0).weekday(), 3);
    assert_eq!(Date(1).weekday(), 4);
    // 1969-12-29 was a Monday, 1969-12-31 a Wednesday.
    assert_eq!(Date(-3).weekday(), 0);
    assert_eq!(Date(-1).weekday(), 2);
    // 2026-12-14 is a Monday; the week wraps through all seven.
    for n in 0..14 {
        assert_eq!(Date(20_801 + n).weekday(), (n % 7) as usize);
    }
    // The extremes do not overflow, and stay an index into seven names.
    assert!(Date(i32::MAX).weekday() < 7);
    assert!(Date(i32::MIN).weekday() < 7);
    assert_eq!(Date(i32::MAX).weekday(), 4);
    assert_eq!(Date(i32::MIN).weekday(), 1);
}

#[test]
fn dates_and_instants_move_by_whole_units_and_stop_at_the_ends() {
    assert_eq!(Date(10).saturating_add(-12), Date(-2));
    assert_eq!(Date(i32::MAX).saturating_add(1), Date(i32::MAX));
    assert_eq!(Date(i32::MIN).saturating_add(i64::MIN), Date(i32::MIN));
    assert_eq!(Date(5).days_since(Date(-3)), 8);
    assert_eq!(
        Date(i32::MIN).days_since(Date(i32::MAX)),
        -(u32::MAX as i64)
    );
    assert_eq!(UtcSeconds(10) + 5, UtcSeconds(15));
    assert_eq!(UtcSeconds(10) - 20, UtcSeconds(-10));
    assert_eq!(UtcSeconds(i64::MAX) + 1, UtcSeconds(i64::MAX));
    assert_eq!(UtcSeconds::MIN - 1, UtcSeconds::MIN);
}

#[test]
fn the_date_is_a_plain_number_on_the_wire() {
    for d in [Date(0), Date(-1), Date(i32::MIN), Date(i32::MAX)] {
        let bytes = minicbor::to_vec(d).unwrap();
        assert_eq!(bytes, minicbor::to_vec(d.0).unwrap());
        assert_eq!(minicbor::decode::<Date>(&bytes).unwrap(), d);
    }
}

#[test]
fn five_days_do_not_decode() {
    let bytes = forecast_bytes(5, |e| (0..5).for_each(|_| put_day(e, None)));
    assert!(minicbor::decode::<Forecast>(&bytes).is_err());
    let bytes = forecast_bytes(4, |e| (0..4).for_each(|_| put_day(e, None)));
    assert!(minicbor::decode::<Forecast>(&bytes).is_ok());
}

/// A set length over the cap is the error, whatever the days hold.
#[test]
fn five_days_are_refused_before_a_bad_day_is_read() {
    let bytes = forecast_bytes(5, |e| (0..5).for_each(|_| put_day(e, Some(200))));
    let err = minicbor::decode::<Forecast>(&bytes).unwrap_err();
    assert!(err.to_string().contains("too many days"), "{err}");
}

/// With no set length, a fifth day is refused as one too many, whatever it holds.
#[test]
fn a_fifth_day_with_no_set_length_is_too_many_before_it_is_read() {
    let mut bytes = Vec::new();
    let mut e = Encoder::new(&mut bytes);
    e.array(2).unwrap().i32(DATE.0).unwrap();
    e.begin_array().unwrap();
    (0..DAYS_MAX).for_each(|_| put_day(&mut e, Some(12)));
    put_day(&mut e, Some(200));
    e.end().unwrap();
    let err = minicbor::decode::<Forecast>(&bytes).unwrap_err();
    assert!(err.to_string().contains("too many days"), "{err}");
}

/// Days with no set length are read to the break, and still capped.
#[test]
fn days_with_no_set_length_decode() {
    let bytes_of = |n: usize| {
        let mut out = Vec::new();
        let mut e = Encoder::new(&mut out);
        e.array(2).unwrap();
        e.i32(DATE.0).unwrap();
        e.begin_array().unwrap();
        (0..n).for_each(|_| put_day(&mut e, Some(12)));
        e.end().unwrap();
        out
    };
    let f = minicbor::decode::<Forecast>(&bytes_of(3)).unwrap();
    assert_eq!(f.days[0].condition, Some(Condition::Sunny));
    assert_eq!(f.days[2].condition, Some(Condition::Sunny));
    assert_eq!(f.days[3], Day::EMPTY);
    let none = minicbor::decode::<Forecast>(&bytes_of(0)).unwrap();
    assert_eq!(none.days, [Day::EMPTY; DAYS_MAX]);
    assert!(minicbor::decode::<Forecast>(&bytes_of(DAYS_MAX)).is_ok());
    let err = minicbor::decode::<Forecast>(&bytes_of(DAYS_MAX + 1)).unwrap_err();
    assert!(err.to_string().contains("too many days"), "{err}");
    // No break before the bytes end.
    let mut cut = bytes_of(2);
    cut.pop();
    assert!(minicbor::decode::<Forecast>(&cut).is_err());
}

#[test]
fn an_unknown_condition_does_not_decode() {
    for n in [15, 200, -1] {
        let bytes = forecast_bytes(1, |e| put_day(e, Some(n)));
        assert!(minicbor::decode::<Forecast>(&bytes).is_err());
    }
    // Null is no condition, and the last known number still reads.
    let bytes = forecast_bytes(2, |e| {
        put_day(e, Some(14));
        put_day(e, None);
    });
    let f = minicbor::decode::<Forecast>(&bytes).unwrap();
    assert_eq!(f.days[0].condition, Some(Condition::WindyVariant));
    assert_eq!(f.days[1].condition, None);
}

#[test]
fn every_condition_round_trips() {
    for n in 0..15 {
        let bytes = forecast_bytes(1, |e| put_day(e, Some(n)));
        let f = minicbor::decode::<Forecast>(&bytes).unwrap();
        let c = f.days[0].condition.unwrap();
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
    let bad = forecast_bytes(1, |e| {
        e.array(1).unwrap().str("not a day").unwrap();
    });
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
                for d in f.days {
                    high += i32::from(d.high.unwrap_or(0));
                }
            }
        }
    }
    let allocations = calls() - before;
    assert_eq!(std::hint::black_box(high), 12);
    assert_eq!(allocations, 0, "a forecast read must not touch the heap");
}

//! The calendar widget: its bytes, its order, its bounds and its sizes.

use minicbor::Encoder;
use protocol::calendar::{Calendar, DAYS_MAX, EVENTS_MAX, Event, Events, TITLE_MAX, When};
use protocol::weather::{Condition, DAYS_MAX as FORECAST_DAYS, Day, Forecast};
use protocol::{
    Context, DashState, Date, EncodeError, FRAME_LIMIT, LayoutId, Read, Slot, Slots, TimeZone,
    ToDevice, UtcMillis, UtcSeconds, Widget, decode, encode, encode_into, overview,
};

/// 2025-12-09, a Tuesday.
const DATE: Date = Date(20_431);
const MIDNIGHT: i64 = 1_765_238_400;

fn timed(start: i64, duration_min: u32, title: &str) -> Event<'_> {
    Event {
        when: When::Timed {
            start: UtcSeconds(start),
            duration_min,
        },
        tentative: false,
        title,
    }
}

fn all_day(date: i32, days: u16, title: &str) -> Event<'_> {
    Event {
        when: When::AllDay {
            date: Date(date),
            days,
        },
        tentative: false,
        title,
    }
}

fn tentative(event: Event<'_>) -> Event<'_> {
    Event {
        tentative: true,
        ..event
    }
}

/// A calendar of `counts.len()` days.
fn calendar<'a>(events: &'a [Event<'a>], counts: &[u16]) -> Calendar<'a> {
    let mut event_counts = [0; DAYS_MAX];
    event_counts[..counts.len()].copy_from_slice(counts);
    Calendar {
        date: DATE,
        days: counts.len() as u8,
        event_counts,
        events: Events::from(events),
    }
}

fn hex(s: &str) -> Vec<u8> {
    let s: String = s.split_whitespace().collect();
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn to_vec(calendar: Calendar<'_>) -> Vec<u8> {
    minicbor::to_vec(Widget::Calendar(calendar)).unwrap()
}

fn read(bytes: &[u8]) -> Result<Calendar<'_>, minicbor::decode::Error> {
    match minicbor::decode::<Widget>(bytes)? {
        Widget::Calendar(c) => Ok(c),
        other => panic!("not a calendar: {other:?}"),
    }
}

fn round_trips(calendar: Calendar<'_>) {
    let bytes = to_vec(calendar);
    assert_eq!(read(&bytes).unwrap(), calendar);
}

#[test]
fn events_round_trip() {
    let events = [
        all_day(20_431, 1, "Bin day"),
        timed(MIDNIGHT + 9 * 3600, 90, "Dentist"),
        tentative(timed(MIDNIGHT + 12 * 3600, 30, "Lunch")),
        tentative(all_day(20_432, 3, "Trip")),
    ];
    let mut sorted = events;
    sorted.sort();
    round_trips(calendar(&sorted, &[0, 2, 0]));
}

#[test]
fn an_empty_title_a_zero_length_event_and_no_events_round_trip() {
    let events = [timed(MIDNIGHT, 0, ""), timed(MIDNIGHT, 0, "x")];
    round_trips(calendar(&events, &[0]));
    round_trips(calendar(&[], &[0, 0, 0, 0]));
    let events = [all_day(0, 1, "")];
    round_trips(calendar(&events, &[0]));
}

#[test]
fn event_counts_round_trip() {
    let events = [timed(MIDNIGHT, 60, "A")];
    // A count may be more than the events sent, and up to 16 bits.
    let c = calendar(&events, &[1, 300, 0, u16::MAX]);
    round_trips(c);
    let bytes = to_vec(c);
    let got = read(&bytes).unwrap();
    assert_eq!(got.days, 4);
    assert_eq!(got.event_counts, [1, 300, 0, u16::MAX]);
}

/// `[2, [date, event_counts, events]]`; an event is `[kind, a, b, title]`.
#[test]
fn the_bytes_are_pinned() {
    let events = [
        all_day(20_431, 2, "Trip"),
        tentative(timed(MIDNIGHT + 9 * 3600, 90, "Gym")),
    ];
    assert_eq!(
        to_vec(calendar(&events, &[0, 3])),
        hex("82 02
             83 19 4fcf  82 00 03
             82
               84 01 19 4fcf 02 64 54726970
               84 02 1a 6937e510 18 5a 63 47796d")
    );
}

/// A start in the 2000s needs all 32 bits; the width a small number takes is not the pin.
#[test]
fn a_timed_event_is_its_start_and_duration_min_in_four_bytes_each_at_most() {
    let bytes = minicbor::to_vec(timed(u32::MAX.into(), u32::MAX, "")).unwrap();
    assert_eq!(bytes, hex("84 00 1a ffffffff 1a ffffffff 60"));
    let bytes = minicbor::to_vec(all_day(0xffff, 0xffff, "")).unwrap();
    assert_eq!(bytes, hex("84 01 19 ffff 19 ffff 60"));
}

const TITLE_40: &str = "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx";

fn largest_event() -> Event<'static> {
    assert_eq!(TITLE_40.len(), TITLE_MAX);
    tentative(timed(u32::MAX.into(), u32::MAX, TITLE_40))
}

#[test]
fn the_largest_event_is_54_bytes() {
    // The array, the kind, 5 for the start, 5 for the duration, the title and its 2-byte head.
    assert_eq!(minicbor::to_vec(largest_event()).unwrap().len(), 54);
    let day = all_day(0xffff, 0xffff, TITLE_40);
    assert_eq!(minicbor::to_vec(day).unwrap().len(), 50);
}

/// The 80 events of the largest widget: each as large as an event goes, in order.
fn largest_events() -> Vec<Event<'static>> {
    (0..EVENTS_MAX as i64)
        .map(|i| tentative(timed(i64::from(u32::MAX) - 79 + i, u32::MAX, TITLE_40)))
        .collect()
}

#[test]
fn the_largest_widget() {
    assert_eq!(EVENTS_MAX, 80);
    let events = largest_events();
    let c = Calendar {
        date: Date(i32::MAX),
        ..calendar(&events, &[u16::MAX; DAYS_MAX])
    };
    let bytes = minicbor::to_vec(c).unwrap();
    // The array, the date, the counts' array and four 3-byte counts, then 80 events and their
    // head.
    assert_eq!(bytes.len(), 1 + 5 + (1 + 4 * 3) + 2 + 80 * 54);
    assert_eq!(bytes.len(), 4_341);
    assert_eq!(to_vec(c).len(), 4_343);
    assert_eq!(minicbor::decode::<Calendar>(&bytes).unwrap(), c);
}

/// The largest event, the 4 bytes of the envelope and two 5-byte integers, an id and a time,
/// fit a frame. That leaves room to send one event alone later.
#[test]
fn the_largest_event_with_an_envelope_and_an_id_and_a_time_fits_a_frame() {
    let event_bytes = minicbor::to_vec(largest_event()).unwrap().len();
    assert_eq!(event_bytes, 54);
    assert!(4 + event_bytes + 5 + 5 <= FRAME_LIMIT);
}

/// Pairs `(a, b)` with `a` before `b`, one for each step of the order.
fn ordered_pairs() -> Vec<(Event<'static>, Event<'static>)> {
    vec![
        // All-day before timed, whatever the dates.
        (all_day(30_000, 1, "z"), timed(0, 60, "a")),
        // All-day: by date, then more days first.
        (all_day(100, 1, "z"), all_day(101, 9, "a")),
        (all_day(100, 3, "z"), all_day(100, 2, "a")),
        // Timed: by start, then longer first.
        (timed(100, 1, "z"), timed(101, 90, "a")),
        (timed(100, 90, "z"), timed(100, 60, "a")),
        (timed(100, 60, "z"), timed(100, 0, "a")),
        // Then the title's bytes: a prefix first, and capitals before lower case.
        (timed(100, 60, "A"), timed(100, 60, "a")),
        (timed(100, 60, "a"), timed(100, 60, "ab")),
        (timed(100, 60, ""), timed(100, 60, "a")),
        (all_day(100, 1, "a"), all_day(100, 1, "b")),
        // Then confirmed before tentative.
        (timed(100, 60, "a"), tentative(timed(100, 60, "a"))),
        (all_day(100, 1, "a"), tentative(all_day(100, 1, "a"))),
        // A tentative event sorts by the earlier steps first.
        (tentative(timed(100, 60, "a")), timed(100, 60, "b")),
    ]
}

/// A calendar's bytes with `events` written as they are, in any order.
fn unordered(events: &[Event<'_>]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    e.array(2).unwrap().u8(2).unwrap();
    e.array(3).unwrap().u16(20_431).unwrap();
    e.array(1).unwrap().u8(0).unwrap();
    e.array(events.len() as u64).unwrap();
    for event in events {
        out.extend(minicbor::to_vec(event).unwrap());
    }
    out
}

#[test]
fn the_order_is_the_table() {
    for (a, b) in ordered_pairs() {
        assert!(a < b, "{a:?} before {b:?}");
        assert!(b > a);
        assert_ne!(a, b);
        let mut both = [b, a];
        both.sort();
        assert_eq!(both, [a, b]);
    }
    let same = timed(1, 1, "a");
    assert_eq!(same.cmp(&same), std::cmp::Ordering::Equal);
}

#[test]
fn the_decoder_takes_each_pair_in_order_and_refuses_it_reversed() {
    for (a, b) in ordered_pairs() {
        let good = unordered(&[a, b]);
        let got = read(&good).unwrap();
        assert_eq!(got.events.iter().collect::<Vec<_>>(), [a, b]);
        assert!(read(&unordered(&[b, a])).is_err(), "{b:?} then {a:?}");
        assert!(read(&unordered(&[a, a])).is_err(), "{a:?} twice");
        // The encoder refuses what the decoder does.
        assert!(minicbor::to_vec(Widget::Calendar(calendar(&[b, a], &[0]))).is_err());
        assert!(minicbor::to_vec(Widget::Calendar(calendar(&[a, a], &[0]))).is_err());
        assert!(minicbor::to_vec(Widget::Calendar(calendar(&[a, b], &[0]))).is_ok());
    }
}

/// A calendar written by hand: the `counts` and `count` events from `events`.
fn raw(counts: &[u64], count: u64, events: impl FnOnce(&mut Encoder<&mut Vec<u8>>)) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    e.array(3).unwrap().u16(20_431).unwrap();
    e.array(counts.len() as u64).unwrap();
    for c in counts {
        e.u64(*c).unwrap();
    }
    e.array(count).unwrap();
    events(&mut e);
    out
}

fn raw_event(e: &mut Encoder<&mut Vec<u8>>, kind: u8, a: u64, b: u64, title: &str) {
    e.array(4)
        .unwrap()
        .u8(kind)
        .unwrap()
        .u64(a)
        .unwrap()
        .u64(b)
        .unwrap()
        .str(title)
        .unwrap();
}

fn refused(bytes: &[u8], why: &str) {
    let err = minicbor::decode::<Calendar>(bytes).unwrap_err();
    assert!(err.to_string().contains(why), "{err}, wanted {why}");
}

#[test]
fn the_hand_written_calendar_reads() {
    let bytes = raw(&[0], 1, |e| raw_event(e, 0, 100, 60, "ok"));
    assert_eq!(
        minicbor::decode::<Calendar>(&bytes).unwrap().events.len(),
        1
    );
}

#[test]
fn a_start_past_u32_is_refused() {
    let bytes = raw(&[0], 1, |e| raw_event(e, 0, 1 << 32, 60, "a"));
    assert!(minicbor::decode::<Calendar>(&bytes).is_err());
    let ok = raw(&[0], 1, |e| raw_event(e, 0, u32::MAX.into(), 60, "a"));
    assert!(minicbor::decode::<Calendar>(&ok).is_ok());
    for start in [1_i64 << 32, -1, i64::MAX, i64::MIN] {
        let events = [timed(start, 1, "a")];
        assert!(minicbor::to_vec(Widget::Calendar(calendar(&events, &[0]))).is_err());
    }
    let events = [timed(u32::MAX.into(), 1, "a")];
    assert!(minicbor::to_vec(Widget::Calendar(calendar(&events, &[0]))).is_ok());
}

#[test]
fn a_date_past_u16_is_refused() {
    let bytes = raw(&[0], 1, |e| raw_event(e, 1, 1 << 16, 1, "a"));
    assert!(minicbor::decode::<Calendar>(&bytes).is_err());
    let bytes = raw(&[0], 1, |e| raw_event(e, 1, 1, 1 << 16, "a"));
    assert!(minicbor::decode::<Calendar>(&bytes).is_err());
    let ok = raw(&[0], 1, |e| raw_event(e, 1, 0xffff, 0xffff, "a"));
    assert!(minicbor::decode::<Calendar>(&ok).is_ok());
    for date in [0x1_0000, -1, i32::MAX, i32::MIN] {
        let events = [all_day(date, 1, "a")];
        assert!(minicbor::to_vec(Widget::Calendar(calendar(&events, &[0]))).is_err());
    }
}

#[test]
fn counts_for_no_days_are_refused_and_more_than_four_are_skipped() {
    refused(&raw(&[], 0, |_| {}), "event counts");
    assert!(minicbor::to_vec(Widget::Calendar(calendar(&[], &[]))).is_err());
    for days in 1..=DAYS_MAX {
        let counts = vec![7_u16; days];
        let bytes = raw(&vec![7; days], 0, |_| {});
        let got = minicbor::decode::<Calendar>(&bytes).unwrap();
        assert_eq!(usize::from(got.days), days);
        assert_eq!(got, calendar(&[], &counts));
        assert!(minicbor::to_vec(Widget::Calendar(calendar(&[], &counts))).is_ok());
    }
    // A reader takes four counts and skips the rest, whatever they are.
    for days in [5_usize, 6, 255] {
        let mut counts = vec![1_u64, 2, 3, 4];
        counts.resize(days, u64::MAX);
        let bytes = raw(&counts, 0, |_| {});
        let got = minicbor::decode::<Calendar>(&bytes).unwrap();
        assert_eq!(got.days, 4);
        assert_eq!(got.event_counts, [1, 2, 3, 4]);
    }
}

#[test]
fn the_days_on_encode_are_from_1_to_4() {
    let encode = |days: u8| {
        let c = Calendar {
            days,
            ..calendar(&[], &[0; DAYS_MAX])
        };
        minicbor::to_vec(Widget::Calendar(c))
    };
    assert!(encode(0).is_err());
    for days in 1..=DAYS_MAX as u8 {
        assert!(encode(days).is_ok());
    }
    for days in [5, 6, 255] {
        assert!(encode(days).is_err());
    }
    // Only the first `days` counts are written.
    let c = Calendar {
        days: 2,
        ..calendar(&[], &[1, 2, 3, 4])
    };
    let bytes = to_vec(c);
    let got = read(&bytes).unwrap();
    assert_eq!((got.days, got.event_counts), (2, [1, 2, 0, 0]));
}

#[test]
fn an_all_day_event_of_no_days_is_refused() {
    let bytes = raw(&[0], 1, |e| raw_event(e, 1, 100, 0, "a"));
    refused(&bytes, "no days");
    let ok = raw(&[0], 1, |e| raw_event(e, 1, 100, 1, "a"));
    assert!(minicbor::decode::<Calendar>(&ok).is_ok());
    let events = [all_day(100, 0, "a")];
    assert!(minicbor::to_vec(Widget::Calendar(calendar(&events, &[0]))).is_err());
    let events = [all_day(100, 1, "a")];
    assert!(minicbor::to_vec(Widget::Calendar(calendar(&events, &[0]))).is_ok());
}

#[test]
fn a_count_past_u16_is_refused() {
    assert!(minicbor::decode::<Calendar>(&raw(&[0xffff], 0, |_| {})).is_ok());
    assert!(minicbor::decode::<Calendar>(&raw(&[0x1_0000], 0, |_| {})).is_err());
    assert!(minicbor::decode::<Calendar>(&raw(&[1, u64::MAX], 0, |_| {})).is_err());
}

#[test]
fn eighty_one_events_are_refused() {
    let at = |i: u64| move |e: &mut Encoder<&mut Vec<u8>>| raw_event(e, 0, i, 1, "");
    let eighty = raw(&[0], 80, |e| (0..80).for_each(|i| at(i)(e)));
    assert_eq!(
        minicbor::decode::<Calendar>(&eighty).unwrap().events.len(),
        80
    );
    // The count is refused before an event is read.
    refused(&raw(&[0], 81, |_| {}), "too many events");
    let events: Vec<_> = (0..81).map(|i| timed(i, 1, "")).collect();
    assert!(minicbor::to_vec(Widget::Calendar(calendar(&events, &[0]))).is_err());
    assert!(minicbor::to_vec(Widget::Calendar(calendar(&events[..80], &[0]))).is_ok());
}

#[test]
fn a_title_of_41_bytes_is_refused() {
    let long = "x".repeat(TITLE_MAX + 1);
    refused(&raw(&[0], 1, |e| raw_event(e, 0, 1, 1, &long)), "title");
    // A multi-byte character counts by its bytes.
    let wide = "é".repeat(TITLE_MAX / 2 + 1);
    assert_eq!(wide.len(), TITLE_MAX + 2);
    assert!(minicbor::decode::<Calendar>(&raw(&[0], 1, |e| raw_event(e, 0, 1, 1, &wide))).is_err());
    let events = [timed(1, 1, &long)];
    assert!(minicbor::to_vec(Widget::Calendar(calendar(&events, &[0]))).is_err());
    let fits = "x".repeat(TITLE_MAX);
    let events = [timed(1, 1, &fits)];
    assert!(minicbor::to_vec(Widget::Calendar(calendar(&events, &[0]))).is_ok());
}

#[test]
fn two_equal_events_and_events_out_of_order_are_refused() {
    let two = raw(&[0], 2, |e| {
        raw_event(e, 0, 5, 1, "a");
        raw_event(e, 0, 5, 1, "a");
    });
    refused(&two, "order");
    let reversed = raw(&[0], 2, |e| {
        raw_event(e, 0, 6, 1, "a");
        raw_event(e, 0, 5, 1, "a");
    });
    refused(&reversed, "order");
    // Only the tentative bit differs: confirmed first.
    let by_bit = |first: u8, second: u8| {
        raw(&[0], 2, |e| {
            raw_event(e, first, 5, 1, "a");
            raw_event(e, second, 5, 1, "a");
        })
    };
    assert!(minicbor::decode::<Calendar>(&by_bit(0, 2)).is_ok());
    assert!(minicbor::decode::<Calendar>(&by_bit(2, 0)).is_err());
}

/// An event written by hand with `items` items after the array head, the first four as `kind`,
/// `a`, `b` and the title and any more as small integers.
fn one_event(kind: u64, items: u64) -> Vec<u8> {
    raw(&[0], 1, |e| {
        e.array(items).unwrap();
        e.u64(kind)
            .unwrap()
            .u8(1)
            .unwrap()
            .u8(1)
            .unwrap()
            .str("a")
            .unwrap();
        for _ in 4..items {
            e.u8(9).unwrap();
        }
    })
}

/// The first event of the calendar in `bytes`.
fn first_event(bytes: &[u8]) -> Event<'_> {
    minicbor::decode::<Calendar>(bytes)
        .unwrap()
        .events
        .iter()
        .next()
        .unwrap()
}

#[test]
fn unknown_kind_bits_are_ignored() {
    let plain = one_event(0, 4);
    let want = first_event(&plain);
    for kind in [4_u64, 8, 128, 252, 256, 1 << 40] {
        let bytes = one_event(kind, 4);
        assert_eq!(first_event(&bytes), want, "kind {kind}");
    }
    let bytes = one_event(2 | 4, 4);
    assert!(first_event(&bytes).tentative);
    let bytes = one_event(1 | 128, 4);
    assert!(matches!(first_event(&bytes).when, When::AllDay { .. }));
}

#[test]
fn extra_event_items_are_skipped() {
    let plain = one_event(0, 4);
    let want = first_event(&plain);
    for items in [5, 6] {
        let bytes = one_event(0, items);
        assert_eq!(first_event(&bytes), want);
    }
    // An event of three items is short.
    assert!(minicbor::decode::<Calendar>(&one_event(0, 3)).is_err());
}

#[test]
fn indefinite_arrays_read_as_the_definite_ones() {
    let definite = raw(&[0, 3], 2, |e| {
        raw_event(e, 1, 300, 2, "b");
        raw_event(e, 0, 100, 60, "a");
    });
    let want = minicbor::decode::<Calendar>(&definite).unwrap();
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    e.begin_array().unwrap();
    e.u16(20_431).unwrap();
    // The counts, with no set length.
    e.begin_array().unwrap();
    e.u8(0).unwrap().u8(3).unwrap().end().unwrap();
    e.begin_array().unwrap();
    raw_event(&mut e, 1, 300, 2, "b");
    e.begin_array().unwrap();
    e.u8(0).unwrap().u8(100).unwrap().u8(60).unwrap();
    e.str("a").unwrap();
    // An extra item, then the event's break.
    e.u8(7).unwrap().end().unwrap();
    // The events' break, an extra calendar item, the calendar's break.
    e.end().unwrap().u8(7).unwrap().end().unwrap();
    let got = minicbor::decode::<Calendar>(&out).unwrap();
    assert_eq!(got, want);
    assert_eq!(got.events.len(), 2);
    // Inside a widget, where the bytes after it are read in place.
    let mut widget = vec![0x82, 0x02];
    widget.extend_from_slice(&out);
    assert_eq!(read(&widget).unwrap(), want);
    // One that never ends is refused.
    assert!(minicbor::decode::<Calendar>(&out[..out.len() - 1]).is_err());
}

#[test]
fn a_calendar_of_more_than_three_items_or_fewer_is_handled() {
    let mut bytes = raw(&[0], 0, |_| {});
    // Four items: the array head says three.
    bytes[0] = 0x84;
    bytes.push(0x07);
    assert!(minicbor::decode::<Calendar>(&bytes).is_ok());
    bytes[0] = 0x82;
    bytes.pop();
    refused(&bytes, "short");
}

#[test]
fn a_bound_error_carries_its_byte_position() {
    // The calendar starts at 0, its counts at 4 and its event at 7: 1 for the array, 3 for the
    // date, 2 for the counts and 1 for the events' head.
    let at = |bytes: &[u8]| minicbor::decode::<Calendar>(bytes).unwrap_err().position();
    assert_eq!(at(&raw(&[], 0, |_| {})), Some(4));
    let long = "a".repeat(TITLE_MAX + 1);
    assert_eq!(at(&raw(&[0], 1, |e| raw_event(e, 0, 1, 1, &long))), Some(7));
}

fn state(slots: Vec<Slot<'_>>) -> DashState<'_> {
    DashState {
        context: Context {
            now: UtcMillis(MIDNIGHT * 1000),
            tz: TimeZone {
                offset_s: 0,
                next: None,
            },
        },
        layout: LayoutId::OVERVIEW,
        slots: Slots::from(slots),
        locale: None,
        kitchen: None,
    }
}

#[test]
fn a_calendar_in_a_middle_slot_round_trips_in_a_state() {
    let events = [all_day(20_431, 1, "Bin day"), timed(MIDNIGHT, 30, "Call")];
    let calendar = calendar(&events, &[0, 1]);
    let mut forecast = [Day::EMPTY; FORECAST_DAYS];
    forecast[0].condition = Some(Condition::Sunny);
    let sent = state(vec![
        Slot {
            id: overview::TOP_2,
            widget: Widget::Weather(Forecast {
                date: DATE,
                days: forecast,
                current: None,
            }),
        },
        Slot {
            id: overview::MIDDLE_2,
            widget: Widget::Calendar(calendar),
        },
        Slot {
            id: overview::BOTTOM_1,
            widget: Widget::Unknown,
        },
    ]);
    let bytes = encode(&ToDevice::State(sent.clone()));
    let Ok(Read::Message(ToDevice::State(got))) = decode::<ToDevice>(&bytes) else {
        panic!("not a state");
    };
    assert_eq!(got, sent);
    let found: Vec<_> = got
        .slots
        .iter()
        .filter_map(|s| match s.widget {
            Widget::Calendar(c) => Some((s.id, c)),
            _ => None,
        })
        .collect();
    assert_eq!(found, [(overview::MIDDLE_2, calendar)]);
}

/// A bad calendar fails the whole state, as any known kind with a bad body does; and the wire
/// refuses to write one.
#[test]
fn a_bad_calendar_fails_the_state_and_is_not_written() {
    let events = [timed(2, 1, "b"), timed(1, 1, "a")];
    let bad = state(vec![Slot {
        id: overview::MIDDLE_1,
        widget: Widget::Calendar(calendar(&events, &[0])),
    }]);
    let mut buf = [0_u8; 256];
    assert_eq!(
        encode_into(&ToDevice::State(bad), &mut buf),
        Err(EncodeError::Invalid)
    );
}

/// A state whose calendar has its events out of order, as bytes: the reader refuses the
/// state, though the calendar is the only fault.
#[test]
fn a_state_with_a_bad_calendar_does_not_decode() {
    let events = [timed(1, 1, "a"), timed(2, 1, "b")];
    let good = state(vec![Slot {
        id: overview::MIDDLE_1,
        widget: Widget::Calendar(calendar(&events, &[0])),
    }]);
    let mut bytes = encode(&ToDevice::State(good));
    assert!(matches!(
        decode::<ToDevice>(&bytes),
        Ok(Read::Message(ToDevice::State(_)))
    ));
    // Swap the two events, which have the same size.
    let first = minicbor::to_vec(events[0]).unwrap();
    let second = minicbor::to_vec(events[1]).unwrap();
    let both = [first.clone(), second.clone()].concat();
    let at = bytes
        .windows(both.len())
        .position(|w| w == both)
        .expect("the events are in the state");
    bytes[at..at + both.len()].copy_from_slice(&[second, first].concat());
    assert!(decode::<ToDevice>(&bytes).is_err());
}

/// A reader that does not know kind 2 skips the body, and keeps its place. Kind 200 stands
/// in for a kind no build knows.
#[test]
fn a_reader_that_does_not_know_the_kind_sees_unknown() {
    let events = [timed(MIDNIGHT, 30, "Call")];
    let bytes = to_vec(calendar(&events, &[0]));
    // `[2, body]`: the kind is one byte.
    assert_eq!(bytes[..2], [0x82, 0x02]);
    let mut unknown = vec![0x82, 0x18, 200];
    unknown.extend_from_slice(&bytes[2..]);
    assert_eq!(
        minicbor::decode::<Widget>(&unknown).unwrap(),
        Widget::Unknown
    );
    // Even a body that would not decode.
    let bad = raw(&[], 0, |_| {});
    let mut unknown = vec![0x82, 0x18, 200];
    unknown.extend_from_slice(&bad);
    assert_eq!(
        minicbor::decode::<Widget>(&unknown).unwrap(),
        Widget::Unknown
    );
    // The body is well-formed CBOR, so a reader that skips it ends where the widget ends.
    let mut d = minicbor::Decoder::new(&bytes);
    assert_eq!(d.array().unwrap(), Some(2));
    assert_eq!(d.u8().unwrap(), 2);
    d.skip().unwrap();
    assert_eq!(d.position(), bytes.len());
}

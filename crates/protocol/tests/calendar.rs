//! The calendar widget: its bytes, its order, its bounds and its sizes.

use minicbor::Encoder;
use protocol::calendar::{Calendar, DAY_EVENTS, DAYS, EVENTS_MAX, Event, Events, TITLE_MAX, When};
use protocol::weather::{Condition, DAYS_MAX, Day, Forecast};
use protocol::{
    CURRENT, Context, DashState, Date, EncodeError, FRAME_LIMIT, LayoutId, Read, Slot, Slots,
    TimeZone, ToDevice, UtcMillis, UtcSeconds, Widget, decode, encode, encode_into, overview,
};

/// 2025-12-09, a Tuesday.
const DATE: Date = Date(20_431);
const MIDNIGHT: i64 = 1_765_238_400;

fn timed(start: i64, minutes: u32, title: &str) -> Event<'_> {
    Event {
        when: When::Timed {
            start: UtcSeconds(start),
            minutes,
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

fn calendar<'a>(events: &'a [Event<'a>], more: &'a [u8]) -> Calendar<'a> {
    Calendar {
        date: DATE,
        days: more.len() as u8,
        partial: false,
        more,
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
    let events = [all_day(0, 0, "")];
    round_trips(calendar(&events, &[0]));
}

#[test]
fn more_and_partial_round_trip() {
    let events = [timed(MIDNIGHT, 60, "A")];
    let c = Calendar {
        partial: true,
        ..calendar(&events, &[0, 7, 0, 255])
    };
    round_trips(c);
    let bytes = to_vec(c);
    assert_eq!(read(&bytes).unwrap().more, [0, 7, 0, 255]);
    assert!(read(&bytes).unwrap().partial);
}

/// `[2, [date, days, partial, more, events]]`; an event is `[kind, a, b, title]`.
#[test]
fn the_bytes_are_pinned() {
    let events = [
        all_day(20_431, 2, "Trip"),
        tentative(timed(MIDNIGHT + 9 * 3600, 90, "Gym")),
    ];
    assert_eq!(
        to_vec(calendar(&events, &[0, 3])),
        hex("82 02
             85 19 4fcf  02  f4  42 0003
             82
               84 01 19 4fcf 02 64 54726970
               84 02 1a 6937e510 18 5a 63 47796d")
    );
}

/// A start in the 2000s needs all 32 bits; the width a small number takes is not the pin.
#[test]
fn a_timed_event_is_its_start_and_minutes_in_four_bytes_each_at_most() {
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
    // The array, the kind, 5 for the start, 5 for the minutes, the title and its 2-byte head.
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
    assert_eq!(EVENTS_MAX, DAYS * DAY_EVENTS);
    let events = largest_events();
    let c = Calendar {
        date: Date(i32::MAX),
        partial: true,
        ..calendar(&events, &[255; DAYS])
    };
    let bytes = minicbor::to_vec(c).unwrap();
    // The array, the date, the days, partial, the more, then 80 events and their head.
    assert_eq!(bytes.len(), 1 + 5 + 1 + 1 + 5 + 2 + 80 * 54);
    assert_eq!(bytes.len(), 4_335);
    assert_eq!(to_vec(c).len(), 4_337);
    assert_eq!(minicbor::decode::<Calendar>(&bytes).unwrap(), c);
}

/// A later message carries one event with a 32-bit id and an issue time in whole seconds in
/// the same flat array, inside the wire's envelope. No such message exists yet; this pins
/// that the largest event in that shape fits a frame, so it never has to shrink later.
#[test]
fn the_one_event_message_fits_a_frame() {
    let event = largest_event();
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    // The envelope: `[major, minor, type, body]`.
    e.array(4)
        .unwrap()
        .u16(CURRENT.major)
        .unwrap()
        .u16(CURRENT.minor)
        .unwrap()
        .u64(15)
        .unwrap();
    let When::Timed { start, minutes } = event.when else {
        unreachable!()
    };
    // The body: `[kind, a, b, title, id, issued]`.
    e.array(6)
        .unwrap()
        .u8(2)
        .unwrap()
        .u32(start.0 as u32)
        .unwrap()
        .u32(minutes)
        .unwrap()
        .str(event.title)
        .unwrap()
        .u32(u32::MAX)
        .unwrap()
        .u32(u32::MAX)
        .unwrap();
    let event_bytes = minicbor::to_vec(event).unwrap().len();
    assert_eq!(event_bytes, 54);
    // The same fields in one array: the event, and 5 bytes each for the id and the time.
    assert_eq!(out.len(), 4 + event_bytes + 10);
    assert_eq!(out.len(), 68);
    assert!(out.len() <= FRAME_LIMIT);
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
    e.array(5)
        .unwrap()
        .u16(20_431)
        .unwrap()
        .u8(1)
        .unwrap()
        .bool(false)
        .unwrap();
    e.bytes(&[0]).unwrap().array(events.len() as u64).unwrap();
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

/// A calendar written by hand: `days`, the `more` bytes and `count` events from `events`.
fn raw(
    days: u8,
    more: &[u8],
    count: u64,
    events: impl FnOnce(&mut Encoder<&mut Vec<u8>>),
) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    e.array(5).unwrap().u16(20_431).unwrap().u8(days).unwrap();
    e.bool(false)
        .unwrap()
        .bytes(more)
        .unwrap()
        .array(count)
        .unwrap();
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
    let bytes = raw(1, &[0], 1, |e| raw_event(e, 0, 100, 60, "ok"));
    assert_eq!(
        minicbor::decode::<Calendar>(&bytes).unwrap().events.len(),
        1
    );
}

#[test]
fn a_start_past_u32_is_refused() {
    let bytes = raw(1, &[0], 1, |e| raw_event(e, 0, 1 << 32, 60, "a"));
    assert!(minicbor::decode::<Calendar>(&bytes).is_err());
    let ok = raw(1, &[0], 1, |e| raw_event(e, 0, u32::MAX.into(), 60, "a"));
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
    let bytes = raw(1, &[0], 1, |e| raw_event(e, 1, 1 << 16, 1, "a"));
    assert!(minicbor::decode::<Calendar>(&bytes).is_err());
    let bytes = raw(1, &[0], 1, |e| raw_event(e, 1, 1, 1 << 16, "a"));
    assert!(minicbor::decode::<Calendar>(&bytes).is_err());
    let ok = raw(1, &[0], 1, |e| raw_event(e, 1, 0xffff, 0xffff, "a"));
    assert!(minicbor::decode::<Calendar>(&ok).is_ok());
    for date in [0x1_0000, -1, i32::MAX, i32::MIN] {
        let events = [all_day(date, 1, "a")];
        assert!(minicbor::to_vec(Widget::Calendar(calendar(&events, &[0]))).is_err());
    }
}

#[test]
fn days_outside_one_to_four_are_refused() {
    for days in [0_u8, 5, 255] {
        let more = vec![0; usize::from(days)];
        refused(&raw(days, &more, 0, |_| {}), "days");
        let c = Calendar {
            days,
            ..calendar(&[], &more)
        };
        assert!(minicbor::to_vec(Widget::Calendar(c)).is_err());
    }
    for days in 1..=4_u8 {
        let more = vec![0; usize::from(days)];
        assert!(minicbor::decode::<Calendar>(&raw(days, &more, 0, |_| {})).is_ok());
    }
}

#[test]
fn more_of_the_wrong_length_is_refused() {
    for (days, more) in [(2, &[0_u8][..]), (1, &[0, 0]), (3, &[]), (4, &[0; 5])] {
        refused(&raw(days, more, 0, |_| {}), "more");
        let c = Calendar {
            days,
            ..calendar(&[], more)
        };
        assert!(minicbor::to_vec(Widget::Calendar(c)).is_err());
    }
}

#[test]
fn eighty_one_events_are_refused() {
    let at = |i: u64| move |e: &mut Encoder<&mut Vec<u8>>| raw_event(e, 0, i, 1, "");
    let eighty = raw(1, &[0], 80, |e| (0..80).for_each(|i| at(i)(e)));
    assert_eq!(
        minicbor::decode::<Calendar>(&eighty).unwrap().events.len(),
        80
    );
    // The count is refused before an event is read.
    refused(&raw(1, &[0], 81, |_| {}), "too many events");
    let events: Vec<_> = (0..81).map(|i| timed(i, 1, "")).collect();
    assert!(minicbor::to_vec(Widget::Calendar(calendar(&events, &[0]))).is_err());
    assert!(minicbor::to_vec(Widget::Calendar(calendar(&events[..80], &[0]))).is_ok());
}

#[test]
fn a_title_of_41_bytes_is_refused() {
    let long = "x".repeat(TITLE_MAX + 1);
    refused(&raw(1, &[0], 1, |e| raw_event(e, 0, 1, 1, &long)), "title");
    // A multi-byte character counts by its bytes.
    let wide = "é".repeat(TITLE_MAX / 2 + 1);
    assert_eq!(wide.len(), TITLE_MAX + 2);
    assert!(
        minicbor::decode::<Calendar>(&raw(1, &[0], 1, |e| raw_event(e, 0, 1, 1, &wide))).is_err()
    );
    let events = [timed(1, 1, &long)];
    assert!(minicbor::to_vec(Widget::Calendar(calendar(&events, &[0]))).is_err());
    let fits = "x".repeat(TITLE_MAX);
    let events = [timed(1, 1, &fits)];
    assert!(minicbor::to_vec(Widget::Calendar(calendar(&events, &[0]))).is_ok());
}

#[test]
fn two_equal_events_and_events_out_of_order_are_refused() {
    let two = raw(1, &[0], 2, |e| {
        raw_event(e, 0, 5, 1, "a");
        raw_event(e, 0, 5, 1, "a");
    });
    refused(&two, "order");
    let reversed = raw(1, &[0], 2, |e| {
        raw_event(e, 0, 6, 1, "a");
        raw_event(e, 0, 5, 1, "a");
    });
    refused(&reversed, "order");
    // Only the tentative bit differs: confirmed first.
    let by_bit = |first: u8, second: u8| {
        raw(1, &[0], 2, |e| {
            raw_event(e, first, 5, 1, "a");
            raw_event(e, second, 5, 1, "a");
        })
    };
    assert!(minicbor::decode::<Calendar>(&by_bit(0, 2)).is_ok());
    assert!(minicbor::decode::<Calendar>(&by_bit(2, 0)).is_err());
}

#[test]
fn an_unknown_kind_is_refused() {
    for kind in [4_u8, 5, 8, 128, 255] {
        refused(&raw(1, &[0], 1, |e| raw_event(e, kind, 1, 1, "a")), "kind");
    }
    for kind in 0..4_u8 {
        assert!(
            minicbor::decode::<Calendar>(&raw(1, &[0], 1, |e| raw_event(e, kind, 1, 1, "a")))
                .is_ok()
        );
    }
}

#[test]
fn an_event_that_is_not_four_items_is_refused() {
    for items in [3_u64, 5] {
        let bytes = raw(1, &[0], 1, |e| {
            e.array(items).unwrap();
            e.u8(0).unwrap().u8(1).unwrap().u8(1).unwrap();
            if items == 5 {
                e.str("a").unwrap().u8(0).unwrap();
            }
        });
        assert!(minicbor::decode::<Calendar>(&bytes).is_err());
    }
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
    }
}

#[test]
fn a_calendar_in_a_middle_slot_round_trips_in_a_state() {
    let events = [all_day(20_431, 1, "Bin day"), timed(MIDNIGHT, 30, "Call")];
    let calendar = calendar(&events, &[0, 1]);
    let mut forecast = [Day::EMPTY; DAYS_MAX];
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
    let bad = raw(0, &[], 0, |_| {});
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

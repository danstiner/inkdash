use minicbor::Encoder;
use protocol::{
    CURRENT, Clock, ClockFormat, Context, DashState, Day, Hello, LayoutId, Locale, Period, Periods,
    Read, Secret, Slot, SlotId, Slots, TimeFormat, TimeZone, TimeZoneChange, ToDevice, UtcMillis,
    Version, Widget, decode, encode, overview,
};

const FIXTURE: &[u8] = include_bytes!("fixtures/state-v1.cbor");
const DIAG: &str = include_str!("fixtures/state-v1.diag");
const LOCALE_FIXTURE: &[u8] = include_bytes!("fixtures/state-v1-locale.cbor");
const LOCALE_DIAG: &str = include_str!("fixtures/state-v1-locale.diag");

fn day<'a>(starts: i64, weekday: &'a str, date: &'a str) -> Day<'a> {
    Day {
        starts: UtcMillis(starts),
        weekday,
        date,
    }
}

fn clock() -> Clock<'static> {
    Clock {
        today: day(1_765_238_400_000, "Tuesday", "9 December"),
        tomorrow: day(1_765_324_800_000, "Wednesday", "10 December"),
    }
}

fn context() -> Context {
    Context {
        now: UtcMillis(1_765_272_900_000),
        tz: TimeZone {
            offset_s: 0,
            next: Some(TimeZoneChange {
                at: UtcMillis(1_772_000_000_000),
                offset_s: 3_600,
            }),
        },
    }
}

fn state() -> DashState<'static> {
    DashState {
        context: context(),
        layout: LayoutId::OVERVIEW,
        slots: Slots::from(vec![Slot {
            id: overview::TOP_1,
            widget: Widget::Clock(clock()),
        }]),
        locale: None,
    }
}

fn heartbeat() -> ToDevice<'static> {
    ToDevice::Heartbeat(context())
}

/// `[major, minor, type, body]` with whatever body bytes the test needs.
fn envelope(
    major: u16,
    minor: u16,
    type_id: u64,
    body: impl FnOnce(&mut Encoder<&mut Vec<u8>>),
) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    e.array(4)
        .unwrap()
        .u16(major)
        .unwrap()
        .u16(minor)
        .unwrap()
        .u64(type_id)
        .unwrap();
    body(&mut e);
    out
}

#[test]
fn a_state_matches_its_fixture() {
    let want = ToDevice::State(state());
    assert_eq!(
        decode::<ToDevice>(FIXTURE).unwrap(),
        Read::Message(want.clone())
    );
    assert_eq!(encode(&want), FIXTURE);
    assert_eq!(minicbor::display(FIXTURE).to_string(), DIAG.trim_end());
}

#[test]
fn every_message_round_trips() {
    let mut no_change = state();
    no_change.context.tz.next = None;
    let messages = [
        ToDevice::State(state()),
        ToDevice::State(no_change),
        heartbeat(),
    ];
    for message in messages {
        assert_eq!(decode(&encode(&message)).unwrap(), Read::Message(message));
    }
}

#[test]
fn another_major_is_not_read() {
    let next = Version {
        major: CURRENT.major + 1,
        minor: 4,
    };
    // Nothing after the version needs to be a message, or even CBOR.
    let mut bytes = envelope(next.major, 4, 7, |e| {
        e.str("not a body").unwrap();
    });
    assert_eq!(
        decode::<ToDevice>(&bytes).unwrap(),
        Read::UpdateNeeded(next)
    );
    bytes.truncate(5);
    bytes[0] = 0x84;
    assert_eq!(
        decode::<ToDevice>(&bytes[..3]).unwrap(),
        Read::UpdateNeeded(next)
    );
}

#[test]
fn an_unknown_type_is_skipped() {
    let bytes = envelope(CURRENT.major, 9, 99, |e| {
        e.map(1).unwrap().str("temp").unwrap().i32(3).unwrap();
    });
    assert_eq!(decode::<ToDevice>(&bytes).unwrap(), Read::Unknown);
}

/// A day as the wire writes it, with `extra` more fields after it.
fn put_day(e: &mut Encoder<&mut Vec<u8>>, starts: i64, weekday: &str, date: &str, extra: bool) {
    e.array(if extra { 4 } else { 3 }).unwrap();
    e.i64(starts)
        .unwrap()
        .str(weekday)
        .unwrap()
        .str(date)
        .unwrap();
    if extra {
        e.f32(1.5).unwrap();
    }
}

/// A clock as the wire writes it.
fn put_clock(e: &mut Encoder<&mut Vec<u8>>) {
    e.array(2).unwrap();
    put_day(e, 1_765_238_400_000, "Tuesday", "9 December", false);
    put_day(e, 1_765_324_800_000, "Wednesday", "10 December", false);
}

/// A state message whose context and layout are `state()`'s, with the slots `slots` writes.
fn state_with_slots(slots: impl FnOnce(&mut Encoder<&mut Vec<u8>>)) -> Vec<u8> {
    envelope(CURRENT.major, 0, 0, |e| {
        e.array(3).unwrap();
        e.array(2).unwrap().i64(1_765_272_900_000).unwrap();
        e.array(2).unwrap().i32(0).unwrap();
        e.array(2)
            .unwrap()
            .i64(1_772_000_000_000)
            .unwrap()
            .i32(3_600)
            .unwrap();
        e.u16(0).unwrap();
        slots(e);
    })
}

#[test]
fn an_unknown_field_is_ignored() {
    // A v1.7 state: one more field in the envelope, the state, the
    // context, the time zone, every slot, the widget, the clock and its days.
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    e.array(5)
        .unwrap()
        .u16(CURRENT.major)
        .unwrap()
        .u16(7)
        .unwrap()
        .u8(0)
        .unwrap();
    e.array(5).unwrap(); // state
    e.array(3).unwrap(); // context
    e.i64(1_765_272_900_000).unwrap();
    e.array(3).unwrap(); // time zone
    e.i32(0).unwrap().null().unwrap().str("dst").unwrap();
    e.str("context extra").unwrap();
    e.u16(0).unwrap(); // layout
    e.array(1).unwrap(); // slots
    e.array(3).unwrap(); // slot
    e.u8(0).unwrap();
    e.array(3).unwrap(); // widget
    e.u8(0).unwrap();
    e.array(3).unwrap(); // clock
    put_day(&mut e, 1_765_238_400_000, "Tuesday", "9 December", true);
    put_day(&mut e, 1_765_324_800_000, "Wednesday", "10 December", true);
    e.str("clock extra").unwrap();
    e.str("widget extra").unwrap();
    e.str("slot extra").unwrap();
    e.null().unwrap(); // locale
    e.str("state extra").unwrap();
    e.str("message extra").unwrap();
    let read = decode::<ToDevice>(&out).unwrap();
    let Read::Message(ToDevice::State(state)) = read else {
        panic!("not a state: {read:?}");
    };
    assert_eq!(state.context.tz.next, None);
    assert_eq!(
        state.slots.iter().collect::<Vec<_>>(),
        self::state().slots.iter().collect::<Vec<_>>()
    );
}

#[test]
fn an_unknown_widget_kind_is_a_placeholder_and_the_rest_still_reads() {
    let bytes = state_with_slots(|e| {
        e.array(3).unwrap();
        e.array(2).unwrap().u8(0).unwrap();
        e.array(2).unwrap().u8(0).unwrap();
        put_clock(e);
        e.array(2).unwrap().u8(3).unwrap();
        e.array(2).unwrap().u16(42).unwrap();
        e.map(1).unwrap().str("temp").unwrap().i32(3).unwrap();
        e.array(2).unwrap().u8(1).unwrap();
        e.array(2).unwrap().u8(0).unwrap();
        put_clock(e);
    });
    let Read::Message(ToDevice::State(state)) = decode::<ToDevice>(&bytes).unwrap() else {
        panic!("not a state");
    };
    assert_eq!(state.context, context());
    let slots: Vec<_> = state.slots.iter().collect();
    assert_eq!(
        slots,
        [
            Slot {
                id: overview::TOP_1,
                widget: Widget::Clock(clock())
            },
            Slot {
                id: overview::MIDDLE_2,
                widget: Widget::Unknown
            },
            Slot {
                id: overview::TOP_2,
                widget: Widget::Clock(clock())
            },
        ]
    );
}

#[test]
fn a_slot_id_over_255_is_skipped_and_the_rest_still_reads() {
    let bytes = state_with_slots(|e| {
        e.array(4).unwrap();
        e.array(2).unwrap().u8(0).unwrap();
        e.array(2).unwrap().u8(0).unwrap();
        put_clock(e);
        // Does not fit a `u8`: skipped, and the slot after it still reads.
        e.array(2).unwrap().u16(300).unwrap();
        e.array(2).unwrap().u8(0).unwrap();
        put_clock(e);
        // Fits, though the overview layout has no such position: yielded, for the layout to ignore.
        e.array(2).unwrap().u8(99).unwrap();
        e.array(2).unwrap().u8(0).unwrap();
        put_clock(e);
        e.array(2).unwrap().u8(6).unwrap();
        e.array(2).unwrap().u8(0).unwrap();
        put_clock(e);
    });
    let Read::Message(ToDevice::State(state)) = decode::<ToDevice>(&bytes).unwrap() else {
        panic!("not a state");
    };
    let ids: Vec<_> = state.slots.iter().map(|s| s.id).collect();
    assert_eq!(ids, [overview::TOP_1, SlotId(99), overview::BOTTOM_2]);
}

#[test]
fn a_widget_of_no_set_length_reads() {
    let bytes = state_with_slots(|e| {
        e.array(1).unwrap();
        e.array(2).unwrap().u8(0).unwrap();
        e.begin_array().unwrap().u8(0).unwrap();
        put_clock(e);
        e.str("extra").unwrap().end().unwrap();
    });
    let Read::Message(ToDevice::State(state)) = decode::<ToDevice>(&bytes).unwrap() else {
        panic!("not a state");
    };
    assert_eq!(state.slots, self::state().slots);
}

#[test]
fn a_widget_too_short_is_an_error_and_does_not_eat_the_next_slot() {
    // `[]`, `[kind]`, and the same with no set length, each followed by a good slot.
    let shorts: [fn(&mut Encoder<&mut Vec<u8>>); 4] = [
        |e| {
            e.array(0).unwrap();
        },
        |e| {
            e.array(1).unwrap().u8(0).unwrap();
        },
        |e| {
            e.begin_array().unwrap().end().unwrap();
        },
        |e| {
            e.begin_array().unwrap().u8(0).unwrap().end().unwrap();
        },
    ];
    for short in shorts {
        let bytes = state_with_slots(|e| {
            e.array(2).unwrap();
            e.array(2).unwrap().u8(0).unwrap();
            short(e);
            e.array(2).unwrap().u8(1).unwrap();
            e.array(2).unwrap().u8(0).unwrap();
            put_clock(e);
        });
        assert!(decode::<ToDevice>(&bytes).is_err());
    }
}

#[test]
fn a_clock_with_a_bad_body_is_an_error() {
    // A known kind must be well formed; only unknown kinds are let through.
    let bytes = state_with_slots(|e| {
        e.array(1).unwrap();
        e.array(2).unwrap().u8(0).unwrap();
        e.array(2)
            .unwrap()
            .u8(0)
            .unwrap()
            .str("not a clock")
            .unwrap();
    });
    assert!(decode::<ToDevice>(&bytes).is_err());
}

#[test]
fn an_unknown_widget_round_trips_as_a_placeholder() {
    let mut s = state();
    s.slots = Slots::from(vec![Slot {
        id: overview::BOTTOM_1,
        widget: Widget::Unknown,
    }]);
    let message = ToDevice::State(s);
    assert_eq!(decode(&encode(&message)).unwrap(), Read::Message(message));
}

#[test]
fn no_version_is_an_error() {
    assert!(decode::<ToDevice>(&envelope(CURRENT.major, 0, 1, |_| {})[..1]).is_err());
    let mut out = Vec::new();
    Encoder::new(&mut out).array(1).unwrap().u8(1).unwrap();
    assert!(decode::<ToDevice>(&out).is_err());
    let mut out = Vec::new();
    Encoder::new(&mut out)
        .array(3)
        .unwrap()
        .str("one")
        .unwrap()
        .u8(0)
        .unwrap()
        .u8(1)
        .unwrap();
    assert!(decode::<ToDevice>(&out).is_err());
    assert!(decode::<ToDevice>(b"{not cbor").is_err());
    assert!(decode::<ToDevice>(&[]).is_err());
}

#[test]
fn the_clock_rolls_over_exactly_at_tomorrows_start() {
    let c = clock();
    let start = c.tomorrow.starts;
    assert_eq!(c.showing(UtcMillis(start.0 - 1)).weekday, "Tuesday");
    assert_eq!(c.showing(start).weekday, "Wednesday");
    assert_eq!(c.showing(UtcMillis(start.0 + 1)).weekday, "Wednesday");
}

#[test]
fn the_clock_has_no_end_so_long_after_it_still_shows_tomorrow() {
    // A known limit, not a promise: the caller must stop showing stale labels.
    let c = clock();
    assert_eq!(c.showing(UtcMillis(0)).date, "9 December");
    assert_eq!(
        c.showing(UtcMillis(c.tomorrow.starts.0 + 10_000_000_000))
            .date,
        "10 December"
    );
}

#[test]
fn a_clock_read_from_the_wire_answers_the_same() {
    let bytes = encode(&ToDevice::State(state()));
    let Read::Message(ToDevice::State(read)) = decode::<ToDevice>(&bytes).unwrap() else {
        panic!("not a state");
    };
    let Some(Slot {
        widget: Widget::Clock(c),
        ..
    }) = read.slots.iter().next()
    else {
        panic!("no clock");
    };
    assert_eq!(c.showing(UtcMillis(1_765_330_000_000)).weekday, "Wednesday");
    assert_eq!(read.slots, state().slots);
}

#[test]
fn a_state_lists_its_slots_in_order() {
    let state = DashState {
        context: Context {
            now: UtcMillis(1_765_272_900_000),
            tz: TimeZone {
                offset_s: 0,
                next: None,
            },
        },
        layout: LayoutId::OVERVIEW,
        slots: Slots::from(vec![
            Slot {
                id: overview::TOP_1,
                widget: Widget::Clock(clock()),
            },
            Slot {
                id: overview::MIDDLE_3,
                widget: Widget::Unknown,
            },
        ]),
        locale: None,
    };
    let ids: Vec<_> = state.slots.iter().map(|s| s.id).collect();
    assert_eq!(ids, [overview::TOP_1, overview::MIDDLE_3]);
    assert_eq!(
        state.slots.iter().next().unwrap().widget,
        Widget::Clock(clock())
    );
}

#[test]
fn a_short_envelope_does_not_read_its_body_from_after_it() {
    // `[major, minor, type]` and then a valid-looking context outside the array.
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    e.array(3)
        .unwrap()
        .u16(CURRENT.major)
        .unwrap()
        .u16(0)
        .unwrap()
        .u8(1)
        .unwrap();
    e.encode(context()).unwrap();
    assert!(decode::<ToDevice>(&out).is_err());
    // The same with no set length.
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    e.begin_array()
        .unwrap()
        .u16(CURRENT.major)
        .unwrap()
        .u16(0)
        .unwrap()
        .u8(1)
        .unwrap()
        .end()
        .unwrap();
    e.encode(context()).unwrap();
    assert!(decode::<ToDevice>(&out).is_err());
}

#[test]
fn version_numbers_are_read_as_any_unsigned_integer() {
    let with_version = |major: u32, minor: u32| {
        let mut out = Vec::new();
        let mut e = Encoder::new(&mut out);
        e.array(4)
            .unwrap()
            .u32(major)
            .unwrap()
            .u32(minor)
            .unwrap()
            .u8(1)
            .unwrap();
        e.encode(context()).unwrap();
        out
    };
    // A minor too wide for u16 within our major still reads.
    assert_eq!(
        decode::<ToDevice>(&with_version(CURRENT.major.into(), 70_000)).unwrap(),
        Read::Message(heartbeat())
    );
    // A major too wide for u16 is another major.
    assert_eq!(
        decode::<ToDevice>(&with_version(70_000, 0)).unwrap(),
        Read::UpdateNeeded(Version {
            major: u16::MAX,
            minor: 0
        })
    );
}

#[test]
fn a_negative_slot_id_is_skipped_and_the_rest_still_reads() {
    let bytes = state_with_slots(|e| {
        e.array(2).unwrap();
        e.array(2).unwrap().i8(-1).unwrap();
        e.array(2).unwrap().u8(0).unwrap();
        put_clock(e);
        e.array(2).unwrap().u8(6).unwrap();
        e.array(2).unwrap().u8(0).unwrap();
        put_clock(e);
    });
    let Read::Message(ToDevice::State(state)) = decode::<ToDevice>(&bytes).unwrap() else {
        panic!("not a state");
    };
    let ids: Vec<_> = state.slots.iter().map(|s| s.id).collect();
    assert_eq!(ids, [overview::BOTTOM_2]);
}

#[test]
fn a_negative_widget_kind_is_a_placeholder() {
    let bytes = state_with_slots(|e| {
        e.array(1).unwrap();
        e.array(2).unwrap().u8(0).unwrap();
        e.array(2).unwrap().i8(-5).unwrap();
        e.map(1).unwrap().str("temp").unwrap().i32(3).unwrap();
    });
    let Read::Message(ToDevice::State(state)) = decode::<ToDevice>(&bytes).unwrap() else {
        panic!("not a state");
    };
    let widgets: Vec<_> = state.slots.iter().map(|s| s.widget).collect();
    assert_eq!(widgets, [Widget::Unknown]);
}

#[test]
fn a_hello_round_trips_through_headers() {
    let hello = Hello {
        protocol: CURRENT,
        device: "0a1b2c".into(),
        firmware: "0.3.1".into(),
    };
    let headers = hello.headers();
    let names: Vec<_> = headers.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, ["Protocol", "Device", "Firmware"]);
    let find = |name: &str| {
        headers
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(Hello::from_headers(find), Some(hello));
    for gone in ["Protocol", "Device", "Firmware"] {
        let missing = |name: &str| if name == gone { None } else { find(name) };
        assert_eq!(Hello::from_headers(missing), None, "without {gone}");
    }
    let empty = |name: &str| {
        if name == "Device" {
            Some("")
        } else {
            find(name)
        }
    };
    assert_eq!(Hello::from_headers(empty), None);
    let bad = |name: &str| {
        if name == "Protocol" {
            Some("one")
        } else {
            find(name)
        }
    };
    assert_eq!(Hello::from_headers(bad), None);
}

#[test]
fn a_secret_never_prints() {
    #[derive(Debug)]
    struct Holder {
        _token: Secret,
    }
    let token = Secret::new("hunter2-token");
    assert_eq!(format!("{token:?}"), "<secret>");
    assert!(!format!("{:#?}", Holder { _token: token }).contains("hunter2"));
    assert_eq!(Secret::new("abc").expose(), "abc");
}

#[test]
fn a_known_type_with_a_bad_body_is_an_error() {
    // No body at all, then a body of the wrong shape.
    assert!(decode::<ToDevice>(&envelope(CURRENT.major, 0, 1, |_| {})[..3]).is_err());
    assert!(
        decode::<ToDevice>(&envelope(CURRENT.major, 0, 1, |e| {
            e.str("heartbeat").unwrap();
        }))
        .is_err()
    );
    assert!(
        decode::<ToDevice>(&envelope(CURRENT.major, 0, 0, |e| {
            e.array(1).unwrap().null().unwrap();
        }))
        .is_err()
    );
}

#[test]
fn the_overview_layout_has_its_numbers() {
    assert_eq!(LayoutId::OVERVIEW, LayoutId(0));
    let numbers = [
        overview::TOP_1,
        overview::TOP_2,
        overview::MIDDLE_1,
        overview::MIDDLE_2,
        overview::MIDDLE_3,
        overview::BOTTOM_1,
        overview::BOTTOM_2,
        overview::BOTTOM_3,
        overview::BOTTOM_4,
    ];
    assert_eq!(numbers.map(|id| id.0), [0, 1, 2, 3, 4, 5, 6, 7, 8]);
}

#[test]
fn the_offset_changes_exactly_at_the_next_change() {
    let at = 1_772_000_000_000;
    let tz = TimeZone {
        offset_s: 0,
        next: Some(TimeZoneChange {
            at: UtcMillis(at),
            offset_s: 3_600,
        }),
    };
    assert_eq!(tz.offset_s_at(UtcMillis(at - 1)), 0);
    assert_eq!(tz.offset_s_at(UtcMillis(at)), 3_600);
    assert_eq!(tz.offset_s_at(UtcMillis(at + 1)), 3_600);
}

#[test]
fn a_zone_with_no_change_keeps_its_offset() {
    let tz = TimeZone {
        offset_s: -18_000,
        next: None,
    };
    assert_eq!(tz.offset_s_at(UtcMillis(0)), -18_000);
    assert_eq!(tz.offset_s_at(UtcMillis(i64::MAX)), -18_000);
}

fn zone(offset_s: i32, next: Option<(i64, i32)>) -> TimeZone {
    TimeZone {
        offset_s,
        next: next.map(|(at, offset_s)| TimeZoneChange {
            at: UtcMillis(at * 1000),
            offset_s,
        }),
    }
}

/// 0 is Monday, as in `Locale::weekdays`.
#[test]
fn the_weekday_is_the_local_one() {
    use protocol::UtcSeconds;
    // 2026-12-14 08:00Z, Monday in UTC and at UTC-8.
    let monday = 1_797_235_200;
    assert_eq!(zone(0, None).weekday_at(UtcSeconds(monday)), 0);
    assert_eq!(zone(-28_800, None).weekday_at(UtcSeconds(monday)), 0);
    // 2026-12-15 02:00Z is Tuesday in UTC but Monday 18:00 at UTC-8.
    assert_eq!(zone(0, None).weekday_at(UtcSeconds(monday + 18 * 3600)), 1);
    assert_eq!(
        zone(-28_800, None).weekday_at(UtcSeconds(monday + 18 * 3600)),
        0
    );
    // East of Greenwich the other way: 2026-12-13 15:00Z is Monday 00:00 at UTC+9.
    assert_eq!(
        zone(32_400, None).weekday_at(UtcSeconds(monday - 17 * 3600)),
        0
    );
    assert_eq!(zone(0, None).weekday_at(UtcSeconds(monday - 17 * 3600)), 6);
    // Before the epoch (Wednesday 1969-12-31), and the week wraps through all seven.
    assert_eq!(zone(0, None).weekday_at(UtcSeconds(-1)), 2);
    for n in 0..14 {
        assert_eq!(
            zone(0, None).weekday_at(UtcSeconds(monday + n * 86_400)),
            (n % 7) as usize
        );
    }
    // The extremes do not overflow.
    zone(0, None).weekday_at(UtcSeconds(i64::MAX));
    zone(0, None).weekday_at(UtcSeconds(i64::MIN));
}

/// US spring forward, 2026-03-08 07:00Z: the offset in force at each day's own start names it.
#[test]
fn a_day_across_a_clock_change_keeps_its_weekday() {
    use protocol::UtcSeconds;
    let tz = zone(-18_000, Some((1_772_953_200, -14_400)));
    // Sunday's midnight at UTC-5, before the change.
    assert_eq!(tz.day_of(UtcSeconds(1_772_946_000)), 6);
    // Monday's midnight at UTC-4, after it. At the old offset it would read Sunday.
    assert_eq!(tz.day_of(UtcSeconds(1_773_028_800)), 0);
}

fn with_locale() -> DashState<'static> {
    DashState {
        locale: Some(Locale {
            time: TimeFormat {
                pattern: "{h}:{mm} {p}",
                with_weekday: "{E} {h}:{mm} {p}",
                periods: Periods::from(&PERIODS[..]),
                clock: ClockFormat::FALLBACK,
            },
            weekdays: ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
            digits: None,
            weekdays_in_time: None,
        }),
        ..state()
    }
}

const PERIODS: [Period<'static>; 2] = [
    Period {
        from: 0,
        label: "AM",
    },
    Period {
        from: 720,
        label: "PM",
    },
];

#[test]
fn a_state_with_a_locale_matches_its_fixture() {
    let want = ToDevice::State(with_locale());
    assert_eq!(
        decode::<ToDevice>(LOCALE_FIXTURE).unwrap(),
        Read::Message(want.clone())
    );
    assert_eq!(encode(&want), LOCALE_FIXTURE);
    assert_eq!(
        minicbor::display(LOCALE_FIXTURE).to_string(),
        LOCALE_DIAG.trim_end()
    );
}

#[test]
fn a_state_with_a_locale_round_trips() {
    let message = ToDevice::State(with_locale());
    assert_eq!(decode(&encode(&message)).unwrap(), Read::Message(message));
}

#[test]
fn a_state_without_a_locale_reads_as_none_and_writes_no_field() {
    let Read::Message(ToDevice::State(read)) = decode::<ToDevice>(FIXTURE).unwrap() else {
        panic!("not a state");
    };
    assert_eq!(read.locale, None);
    assert_eq!(encode(&ToDevice::State(state())), FIXTURE);
}

/// The locale fixture with its periods (`[[0, "AM"], [720, "PM"]]`) replaced by `bytes`.
fn locale_with_periods(bytes: &[u8]) -> Vec<u8> {
    let periods = [
        0x82, 0x82, 0x00, 0x62, b'A', b'M', 0x82, 0x19, 0x02, 0xd0, 0x62, b'P', b'M',
    ];
    let at = LOCALE_FIXTURE
        .windows(periods.len())
        .position(|w| w == periods)
        .expect("the fixture holds its periods");
    let mut out = LOCALE_FIXTURE[..at].to_vec();
    out.extend_from_slice(bytes);
    out.extend_from_slice(&LOCALE_FIXTURE[at + periods.len()..]);
    out
}

#[test]
fn periods_of_no_set_length_read() {
    let bytes = locale_with_periods(&[
        0x9f, 0x82, 0x00, 0x62, b'A', b'M', 0x82, 0x19, 0x02, 0xd0, 0x62, b'P', b'M', 0xff,
    ]);
    let Read::Message(ToDevice::State(read)) = decode::<ToDevice>(&bytes).unwrap() else {
        panic!("not a state");
    };
    assert_eq!(read, with_locale());
}

#[test]
fn malformed_periods_fail_the_state_like_a_bad_clock() {
    let bad: [&[u8]; 6] = [
        // Not an array.
        &[0x62, b'A', b'M'],
        // A period that is not an array.
        &[0x81, 0x00],
        // A period too short: `[0]`.
        &[0x81, 0x81, 0x00],
        // A period whose label is a number.
        &[0x81, 0x82, 0x00, 0x01],
        // No set length and no break before the state ends.
        &[0x9f, 0x82, 0x00, 0x62, b'A', b'M'],
        // Says two periods, holds one.
        &[0x82, 0x82, 0x00, 0x62, b'A', b'M'],
    ];
    for periods in bad {
        assert!(
            decode::<ToDevice>(&locale_with_periods(periods)).is_err(),
            "{periods:02x?}"
        );
    }
}

/// US fall back, 2026-11-01 06:00Z, with the state sent after the change: the zone holds
/// only the new offset, which does not fit the midnight before it, so the day is named by
/// its noon.
#[test]
fn a_day_is_named_across_the_clocks_going_back() {
    use protocol::UtcSeconds;
    // Sunday's midnight is 04:00Z, at UTC-4. At the new offset that is Saturday 23:00.
    let starts = UtcSeconds(1_793_505_600);
    let after = zone(-18_000, None);
    assert_eq!(after.weekday_at(starts), 5);
    assert_eq!(after.day_of(starts), 6);
    // Sent before the change, with it still ahead.
    let before = zone(-14_400, Some((1_793_512_800, -18_000)));
    assert_eq!(before.day_of(starts), 6);
    // Monday starts at 05:00Z.
    assert_eq!(after.day_of(UtcSeconds(1_793_595_600)), 0);
}

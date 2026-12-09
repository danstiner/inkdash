use minicbor::Encoder;
use protocol::{
    CURRENT, Clock, Context, DashState, Day, Hello, LayoutId, Read, Secret, Slot, SlotId, Slots,
    Stamp, TimeZone, TimeZoneChange, ToDevice, UtcMillis, Version, Widget, decode, encode,
};

const FIXTURE: &[u8] = include_bytes!("fixtures/state-v1.cbor");
const DIAG: &str = include_str!("fixtures/state-v1.diag");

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

fn stamp() -> Stamp<'static> {
    Stamp {
        time: "09:35",
        day: "Tuesday",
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
        layout: LayoutId::HOME,
        slots: Slots::from(vec![Slot {
            id: SlotId::Top1,
            widget: Widget::Clock(clock()),
        }]),
    }
}

fn heartbeat() -> ToDevice<'static> {
    ToDevice::Heartbeat {
        stamp: stamp(),
        context: context(),
    }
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
    let want = ToDevice::State {
        stamp: stamp(),
        state: state(),
    };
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
        ToDevice::State {
            stamp: stamp(),
            state: state(),
        },
        ToDevice::State {
            stamp: stamp(),
            state: no_change,
        },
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
    let bytes = envelope(1, 9, 99, |e| {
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
    envelope(1, 0, 0, |e| {
        e.array(2).unwrap();
        e.array(2)
            .unwrap()
            .str("09:35")
            .unwrap()
            .str("Tuesday")
            .unwrap();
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
    // A v1.7 state: one more field in the envelope, the body, the stamp, the state, the
    // context, the zone, every slot, the widget, the clock and its days.
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    e.array(5)
        .unwrap()
        .u16(1)
        .unwrap()
        .u16(7)
        .unwrap()
        .u8(0)
        .unwrap();
    e.array(3).unwrap(); // body
    e.array(3).unwrap(); // stamp
    e.str("09:35")
        .unwrap()
        .str("Tuesday")
        .unwrap()
        .bool(true)
        .unwrap();
    e.array(4).unwrap(); // state
    e.array(3).unwrap(); // context
    e.i64(1_765_272_900_000).unwrap();
    e.array(3).unwrap(); // zone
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
    e.str("state extra").unwrap();
    e.str("body extra").unwrap();
    e.str("message extra").unwrap();
    let read = decode::<ToDevice>(&out).unwrap();
    let Read::Message(ToDevice::State { stamp, state }) = read else {
        panic!("not a state: {read:?}");
    };
    assert_eq!(stamp.time, "09:35");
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
    let Read::Message(ToDevice::State { state, .. }) = decode::<ToDevice>(&bytes).unwrap() else {
        panic!("not a state");
    };
    assert_eq!(state.context, context());
    let slots: Vec<_> = state.slots.iter().collect();
    assert_eq!(
        slots,
        [
            Slot {
                id: SlotId::Top1,
                widget: Widget::Clock(clock())
            },
            Slot {
                id: SlotId::Card1,
                widget: Widget::Unknown
            },
            Slot {
                id: SlotId::Top2,
                widget: Widget::Clock(clock())
            },
        ]
    );
}

#[test]
fn an_unknown_slot_id_is_ignored_and_the_rest_still_reads() {
    let bytes = state_with_slots(|e| {
        e.array(3).unwrap();
        e.array(2).unwrap().u8(0).unwrap();
        e.array(2).unwrap().u8(0).unwrap();
        put_clock(e);
        e.array(2).unwrap().u16(99).unwrap();
        e.array(2).unwrap().u8(0).unwrap();
        put_clock(e);
        e.array(2).unwrap().u8(6).unwrap();
        e.array(2).unwrap().u8(0).unwrap();
        put_clock(e);
    });
    let Read::Message(ToDevice::State { state, .. }) = decode::<ToDevice>(&bytes).unwrap() else {
        panic!("not a state");
    };
    let ids: Vec<_> = state.slots.iter().map(|s| s.id).collect();
    assert_eq!(ids, [SlotId::Top1, SlotId::Card4]);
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
    let Read::Message(ToDevice::State { state, .. }) = decode::<ToDevice>(&bytes).unwrap() else {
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
        id: SlotId::Card3,
        widget: Widget::Unknown,
    }]);
    let message = ToDevice::State {
        stamp: stamp(),
        state: s,
    };
    assert_eq!(decode(&encode(&message)).unwrap(), Read::Message(message));
}

#[test]
fn no_version_is_an_error() {
    assert!(decode::<ToDevice>(&envelope(1, 0, 1, |_| {})[..1]).is_err());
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
fn a_clock_read_from_the_wire_answers_the_same() {
    let bytes = encode(&ToDevice::State {
        stamp: stamp(),
        state: state(),
    });
    let Read::Message(ToDevice::State { state: read, .. }) = decode::<ToDevice>(&bytes).unwrap()
    else {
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
fn a_hello_round_trips_through_headers() {
    let hello = Hello {
        protocol: CURRENT,
        device: "e1003-0042".into(),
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
    let missing = |name: &str| {
        if name == "Device" { None } else { find(name) }
    };
    assert_eq!(Hello::from_headers(missing), None);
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
    assert!(decode::<ToDevice>(&envelope(1, 0, 1, |_| {})[..3]).is_err());
    assert!(
        decode::<ToDevice>(&envelope(1, 0, 1, |e| {
            e.str("heartbeat").unwrap();
        }))
        .is_err()
    );
    assert!(
        decode::<ToDevice>(&envelope(1, 0, 0, |e| {
            e.array(1).unwrap().null().unwrap();
        }))
        .is_err()
    );
}

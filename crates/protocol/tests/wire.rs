use minicbor::Encoder;
use protocol::{
    CURRENT, DashState, Day, Days, Hello, Masthead, Read, Secret, Stamp, ToDevice, UtcMillis,
    Version, Zone, ZoneChange, decode, encode,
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

fn masthead() -> Masthead<'static> {
    Masthead {
        days: Days::from(vec![
            day(1_765_238_400_000, "Tuesday", "9 December"),
            day(1_765_324_800_000, "Wednesday", "10 December"),
            day(1_765_411_200_000, "Thursday", "11 December"),
        ]),
    }
}

fn stamp() -> Stamp<'static> {
    Stamp {
        at: UtcMillis(1_765_272_900_000),
        time: "09:35",
        day: "Tuesday",
    }
}

fn state() -> DashState<'static> {
    DashState {
        zone: Zone {
            offset_s: 0,
            next: Some(ZoneChange {
                at: UtcMillis(1_772_000_000_000),
                offset_s: 3_600,
            }),
        },
        masthead: masthead(),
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
    no_change.zone.next = None;
    let messages = [
        ToDevice::State {
            stamp: stamp(),
            state: state(),
        },
        ToDevice::State {
            stamp: stamp(),
            state: no_change,
        },
        ToDevice::Heartbeat { stamp: stamp() },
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

#[test]
fn an_unknown_field_is_ignored() {
    // A v1.7 state: one more field in the envelope, the body, the stamp, the state,
    // the zone, the masthead and every day.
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
    e.array(4).unwrap(); // stamp
    e.i64(1_765_272_900_000)
        .unwrap()
        .str("09:35")
        .unwrap()
        .str("Tuesday")
        .unwrap();
    e.bool(true).unwrap();
    e.array(3).unwrap(); // state
    e.array(3).unwrap(); // zone
    e.i32(0).unwrap().null().unwrap().str("dst").unwrap();
    e.array(2).unwrap(); // masthead
    e.array(1).unwrap(); // days
    e.array(4).unwrap(); // day
    e.i64(1_765_238_400_000)
        .unwrap()
        .str("Tuesday")
        .unwrap()
        .str("9 December")
        .unwrap();
    e.f32(1.5).unwrap();
    e.str("moon").unwrap();
    e.str("state extra").unwrap();
    e.str("body extra").unwrap();
    e.str("message extra").unwrap();
    let read = decode::<ToDevice>(&out).unwrap();
    let Read::Message(ToDevice::State { stamp, state }) = read else {
        panic!("not a state: {read:?}");
    };
    assert_eq!(stamp.time, "09:35");
    assert_eq!(state.zone.next, None);
    assert_eq!(state.masthead.days.iter().count(), 1);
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
fn the_day_changes_exactly_at_its_start() {
    let m = masthead();
    let starts: Vec<_> = m.days.iter().map(|d| d.starts).collect();
    let second = starts[1];
    let before = UtcMillis(second.0 - 1);
    assert_eq!(m.day_at(before).unwrap().weekday, "Tuesday");
    assert_eq!(m.day_at(second).unwrap().weekday, "Wednesday");
    assert_eq!(m.next_start(before), Some(second));
    assert_eq!(m.next_start(second), Some(starts[2]));
    assert_eq!(m.day_at(UtcMillis(0)).unwrap().weekday, "Tuesday");
}

#[test]
fn past_the_last_day_is_the_last_day() {
    let m = masthead();
    let last = m.days.iter().last().unwrap().starts;
    let late = UtcMillis(last.0 + 10_000_000_000);
    assert_eq!(m.day_at(late).unwrap().weekday, "Thursday");
    assert_eq!(m.next_start(late), None);
    let empty = Masthead {
        days: Days::from(vec![]),
    };
    assert!(empty.day_at(late).is_none());
}

#[test]
fn a_masthead_read_from_the_wire_answers_the_same() {
    let bytes = encode(&ToDevice::State {
        stamp: stamp(),
        state: state(),
    });
    let Read::Message(ToDevice::State { state: read, .. }) = decode::<ToDevice>(&bytes).unwrap()
    else {
        panic!("not a state");
    };
    assert_eq!(
        read.masthead
            .day_at(UtcMillis(1_765_330_000_000))
            .unwrap()
            .weekday,
        "Wednesday"
    );
    assert_eq!(read.masthead, masthead());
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
    assert_eq!(
        names,
        [
            "X-Inkdash-Protocol",
            "X-Inkdash-Device",
            "X-Inkdash-Firmware"
        ]
    );
    let find = |name: &str| {
        headers
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(Hello::from_headers(find), Some(hello));
    let missing = |name: &str| {
        if name == "X-Inkdash-Device" {
            None
        } else {
            find(name)
        }
    };
    assert_eq!(Hello::from_headers(missing), None);
    let bad = |name: &str| {
        if name == "X-Inkdash-Protocol" {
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

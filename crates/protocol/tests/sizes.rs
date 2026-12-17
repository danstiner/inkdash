//! The largest encoded size of each small message, as plain numbers: a field that grows shows
//! up here in review. Every variable-length field is at its maximum, every optional is
//! present, and every number is as wide as it goes.

use protocol::{
    AppSlot, CHUNK, Capture, Captured, Chunk, Context, FRAME_LIMIT, FRAME_TARGET, FromDevice, Held,
    Id, Kind, LOG_MAX, Log, Logged, Offer, Outcome, PIECE_MAX, Part, REASON_MAX, Reason, Report,
    SlotState, TAG_MAX, Tag, TimeZone, TimeZoneChange, ToDevice, Using, UtcMillis, UtcSeconds,
    Verdict, Want, Why, encode,
};

fn id() -> Id {
    Id::new([0xff; protocol::ID_LEN])
}

fn context() -> Context {
    Context {
        now: UtcMillis(i64::MIN),
        tz: TimeZone {
            offset_s: i32::MIN,
            next: Some(TimeZoneChange {
                at: UtcSeconds(i64::MIN),
                offset_s: i32::MIN,
            }),
        },
    }
}

/// The last chunk index whose first byte is within a `u32`.
const LAST_INDEX: u32 = u32::MAX / CHUNK;

#[test]
fn heartbeat() {
    let n = encode(&ToDevice::Heartbeat(context())).len();
    assert_eq!(n, 35);
    assert!(n <= FRAME_TARGET);
}

#[test]
fn offer() {
    let n = encode(&ToDevice::Offer(Offer {
        kind: Kind::Locale,
        id: id(),
        size: u32::MAX,
    }))
    .len();
    assert_eq!(n, 28);
    assert!(n <= FRAME_TARGET);
}

#[test]
fn want() {
    let n = encode(&FromDevice::Want(Want {
        kind: Kind::Locale,
        index: LAST_INDEX,
    }))
    .len();
    assert_eq!(n, 11);
    assert!(n <= FRAME_TARGET);
}

#[test]
fn outcome() {
    let n = encode(&FromDevice::Outcome(Outcome {
        kind: Kind::Locale,
        id: id(),
        verdict: Verdict::Failed(Reason::Unreadable),
    }))
    .len();
    assert_eq!(n, 25);
    assert!(n <= FRAME_TARGET);
}

#[test]
fn report() {
    let n = encode(&FromDevice::Report(Report {
        slot: AppSlot::Ota1,
        state: SlotState::NoRollbackState,
        app: id(),
        locale: Held::Header {
            format: u16::MAX,
            tag: Tag::new(&"a".repeat(TAG_MAX)).unwrap(),
            id: id(),
        },
        using: Using::BuiltIn(Why::NotSettled),
    }))
    .len();
    assert_eq!(n, 68);
    // Over the target on purpose: it is rare, and it still fits one frame of the hard limit.
    assert!(n > FRAME_TARGET && n <= FRAME_LIMIT);
}

/// A chunk's size is its data plus this; not held to either limit, since it travels by Wi-Fi.
#[test]
fn chunk_overhead() {
    let data = vec![0; CHUNK as usize];
    let n = encode(&ToDevice::Chunk(Chunk {
        kind: Kind::Locale,
        index: LAST_INDEX,
        data: &data,
    }))
    .len();
    assert_eq!(n - data.len(), 14);
}

/// A log's size is its lines plus this; not held to either limit, since it travels by Wi-Fi.
/// The largest log, every number at its widest, fits 4 KiB.
#[test]
fn log_overhead() {
    let lines = vec![0; LOG_MAX];
    let n = encode(&FromDevice::Log(Log {
        store: u32::MAX,
        boot: u32::MAX,
        // The last first number that leaves room for the 2,000 records: as wide as u32::MAX.
        first: u32::MAX - (LOG_MAX / 2) as u32,
        lost: u32::MAX,
        lines: &lines,
    }))
    .len();
    assert_eq!(n - lines.len(), 28);
    assert_eq!(n, 4028);
    assert!(n <= 4 * 1024);
}

#[test]
fn logged() {
    let n = encode(&ToDevice::Logged(Logged {
        store: u32::MAX,
        next: u32::MAX,
    }))
    .len();
    assert_eq!(n, 15);
    assert!(n <= FRAME_TARGET);
}

#[test]
fn capture() {
    let n = encode(&ToDevice::Capture(Capture { id: u32::MAX })).len();
    assert_eq!(n, 10);
    assert!(n <= FRAME_TARGET);
}

#[test]
fn captured_begin() {
    let n = encode(&FromDevice::Captured(Captured {
        id: u32::MAX,
        part: Part::Begin {
            width: u16::MAX - 3,
            height: u16::MAX,
            bytes: (u16::MAX as u32 - 3) * u16::MAX as u32 / 2,
        },
    }))
    .len();
    assert_eq!(n, 24);
    assert!(n <= FRAME_TARGET);
}

#[test]
fn captured_end() {
    let n = encode(&FromDevice::Captured(Captured {
        id: u32::MAX,
        part: Part::End {
            pieces: u32::MAX,
            bytes: u32::MAX,
            hash: u32::MAX,
        },
    }))
    .len();
    assert_eq!(n, 28);
    assert!(n <= FRAME_TARGET);
}

#[test]
fn captured_failed() {
    let reason = "r".repeat(REASON_MAX);
    let n = encode(&FromDevice::Captured(Captured {
        id: u32::MAX,
        part: Part::Failed(&reason),
    }))
    .len();
    assert_eq!(n, 55);
    assert!(n <= FRAME_TARGET);
}

/// A piece's size is its bytes plus this; not held to either limit, since it travels by
/// Wi-Fi. The largest piece fits 4 KiB.
#[test]
fn captured_piece_overhead() {
    let piece = vec![0; PIECE_MAX];
    let n = encode(&FromDevice::Captured(Captured {
        id: u32::MAX,
        part: Part::Piece(&piece),
    }))
    .len();
    assert_eq!(n - piece.len(), 16);
    assert_eq!(n, 4016);
    assert!(n <= 4 * 1024);
}

/// A state has no largest size: its strings and slots are not bounded by the protocol, and
/// the decoder enforces no limit. These are the two committed examples, a clock alone and a
/// clock with a locale; both span fragments on Thread, and neither is held to a limit.
#[test]
fn state_examples() {
    assert_eq!(include_bytes!("fixtures/state-v1.cbor").len(), 86);
    assert_eq!(include_bytes!("fixtures/state-v1-locale.cbor").len(), 164);
}

/// Four full days and a current reading: the widest numbers and times. A state may
/// fragment, so this is held to no frame limit. Ordinary days, with small degrees,
/// take 4 bytes each.
#[test]
fn full_forecast() {
    use protocol::weather::{Condition, DAYS_MAX, Day, Forecast, Reading};
    use protocol::{Date, UtcSeconds};
    let days = [Day {
        condition: Some(Condition::WindyVariant),
        high: Some(i16::MIN),
        low: Some(i16::MIN),
    }; DAYS_MAX];
    let forecast = Forecast {
        date: Date(i32::MIN),
        days,
        current: Some(Reading {
            degrees: i16::MIN,
            observed: UtcSeconds(i64::MIN),
        }),
    };
    let n = minicbor::to_vec(protocol::Widget::Weather(forecast))
        .unwrap()
        .len();
    assert_eq!(n, 54);
}

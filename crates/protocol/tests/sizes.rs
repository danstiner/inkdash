//! The largest encoded size of each small message, as plain numbers: a field that grows shows
//! up here in review. Every variable-length field is at its maximum, every optional is
//! present, and every number is as wide as it goes.

use protocol::{
    AppSlot, Battery, Chunk, Context, FRAME_LIMIT, FRAME_TARGET, FromDevice, Held, Id, Kind,
    MAX_CHUNK, Offer, Outcome, Reason, Report, SlotState, TAG_MAX, Tag, TimeZone, TimeZoneChange,
    ToDevice, Using, UtcMillis, Verdict, Want, Why, encode,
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
                at: UtcMillis(i64::MIN),
                offset_s: i32::MIN,
            }),
        },
    }
}

/// The last `u32` a span of `MAX_CHUNK` bytes may start at.
const LAST_OFFSET: u32 = u32::MAX - MAX_CHUNK;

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
        offset: LAST_OFFSET,
        length: MAX_CHUNK,
    }))
    .len();
    assert_eq!(n, 14);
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
        battery: Some(Battery {
            percent: 100,
            charging: true,
        }),
    }))
    .len();
    assert_eq!(n, 72);
    // Over the target on purpose: it is rare, and it still fits one frame of the hard limit.
    assert!(n > FRAME_TARGET && n <= FRAME_LIMIT);
}

/// A chunk's size is its data plus this; not held to either limit, since it travels by Wi-Fi.
#[test]
fn chunk_overhead() {
    let data = vec![0; MAX_CHUNK as usize];
    let n = encode(&ToDevice::Chunk(Chunk {
        kind: Kind::Locale,
        offset: LAST_OFFSET,
        data: &data,
    }))
    .len();
    assert_eq!(n - data.len(), 14);
}

/// A state has no largest size: its strings and slots are not bounded by the protocol, and
/// the decoder enforces no limit. These are the two committed examples, a clock alone and a
/// clock with a locale; both span fragments on Thread, and neither is held to a limit.
#[test]
fn state_examples() {
    assert_eq!(include_bytes!("fixtures/state-v1.cbor").len(), 98);
    assert_eq!(include_bytes!("fixtures/state-v1-locale.cbor").len(), 176);
}

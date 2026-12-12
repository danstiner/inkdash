use minicbor::Encoder;
use protocol::{
    AppSlot, CURRENT, Chunk, EncodeError, FromDevice, Kind, MAX_CHUNK, Offer, Outcome, Read,
    Reason, Report, SlotState, ToDevice, Verdict, Want, decode, encode, encode_into,
};

fn report() -> Report {
    Report {
        slot: AppSlot::Ota1,
        state: SlotState::Pending,
        app: 1,
        fonts_wanted: 2,
        fonts_found: None,
        fonts_in_use: true,
        fonts_staged: Some(3),
    }
}

fn offer() -> Offer {
    Offer {
        kind: Kind::App,
        id: 0x0102_0304_0506_0708,
        size: 4_000_000,
    }
}

fn want() -> Want {
    Want {
        kind: Kind::Fonts,
        id: 5,
        offset: 65_536,
        length: 65_536,
    }
}

fn outcome(kind: Kind, verdict: Verdict) -> Outcome {
    Outcome {
        kind,
        id: 5,
        verdict,
    }
}

/// `[1, 0, type, body]`, the body written by `body`.
fn envelope(type_id: u64, body: impl FnOnce(&mut Encoder<&mut Vec<u8>>)) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    e.array(4)
        .unwrap()
        .u16(CURRENT.major)
        .unwrap()
        .u16(CURRENT.minor)
        .unwrap()
        .u64(type_id)
        .unwrap();
    body(&mut e);
    out
}

fn from_device(bytes: &[u8]) -> Result<Read<FromDevice>, protocol::Error> {
    decode(bytes)
}

fn to_device(bytes: &[u8]) -> Result<Read<ToDevice<'_>>, protocol::Error> {
    decode(bytes)
}

#[test]
fn messages_have_the_bytes_the_wire_pins() {
    let data = [0xaa, 0xbb, 0xcc];
    let chunk = Chunk {
        kind: Kind::App,
        id: 5,
        offset: 0,
        data: &data,
    };
    let sent: [(ToDevice, &[u8]); 2] = [
        (
            ToDevice::Offer(offer()),
            &[
                0x84, 1, 0, 2, 0x83, 0, 0x1b, 1, 2, 3, 4, 5, 6, 7, 8, 0x1a, 0, 0x3d, 9, 0,
            ],
        ),
        (
            ToDevice::Chunk(chunk),
            &[0x84, 1, 0, 3, 0x84, 0, 5, 0, 0x43, 0xaa, 0xbb, 0xcc],
        ),
    ];
    for (message, bytes) in sent {
        assert_eq!(encode(&message), bytes);
        assert_eq!(to_device_read(bytes), message);
    }
    let heard: [(FromDevice, &[u8]); 5] = [
        (
            FromDevice::Report(report()),
            &[0x84, 1, 0, 0, 0x87, 1, 1, 1, 2, 0xf6, 0xf5, 3],
        ),
        (
            FromDevice::Want(want()),
            &[
                0x84, 1, 0, 1, 0x84, 1, 5, 0x1a, 0, 1, 0, 0, 0x1a, 0, 1, 0, 0,
            ],
        ),
        (
            FromDevice::Outcome(outcome(Kind::App, Verdict::Written)),
            &[0x84, 1, 0, 2, 0x83, 0, 5, 0],
        ),
        (
            FromDevice::Outcome(outcome(Kind::Fonts, Verdict::Refused(Reason::Pending))),
            &[0x84, 1, 0, 2, 0x84, 1, 5, 1, 0],
        ),
        (
            FromDevice::Outcome(outcome(Kind::App, Verdict::Failed(Reason::Verify))),
            &[0x84, 1, 0, 2, 0x84, 0, 5, 2, 7],
        ),
    ];
    for (message, bytes) in heard {
        assert_eq!(encode(&message), bytes);
        assert_eq!(from_device(bytes).unwrap(), Read::Message(message));
    }
}

fn to_device_read(bytes: &[u8]) -> ToDevice<'_> {
    match to_device(bytes).unwrap() {
        Read::Message(m) => m,
        other => panic!("not a message: {other:?}"),
    }
}

#[test]
fn every_message_round_trips() {
    let data = vec![7; MAX_CHUNK as usize];
    let chunks = [
        Chunk {
            kind: Kind::Fonts,
            id: u64::MAX,
            offset: u32::MAX - 1,
            data: &data[..1],
        },
        Chunk {
            kind: Kind::App,
            id: 0,
            offset: 0,
            data: &data,
        },
    ];
    for chunk in chunks {
        let message = ToDevice::Chunk(chunk);
        assert_eq!(to_device_read(&encode(&message)), message);
    }
    for kind in [Kind::App, Kind::Fonts] {
        for size in [0, 1, u32::MAX] {
            let message = ToDevice::Offer(Offer { kind, id: 9, size });
            assert_eq!(to_device_read(&encode(&message)), message);
        }
    }
    let mut messages = vec![];
    for slot in [AppSlot::Ota0, AppSlot::Ota1] {
        for state in [
            SlotState::Confirmed,
            SlotState::Pending,
            SlotState::NoRollbackState,
        ] {
            for found in [None, Some(0), Some(u64::MAX)] {
                messages.push(FromDevice::Report(Report {
                    slot,
                    state,
                    app: u64::MAX,
                    fonts_wanted: 0,
                    fonts_found: found,
                    fonts_in_use: found.is_some(),
                    fonts_staged: found,
                }));
            }
        }
    }
    for (offset, length) in [(0, 1), (u32::MAX - MAX_CHUNK, MAX_CHUNK), (5, 4096)] {
        messages.push(FromDevice::Want(Want {
            kind: Kind::App,
            id: 1,
            offset,
            length,
        }));
    }
    let reasons = [
        Reason::Pending,
        Reason::TooLarge,
        Reason::NotWanted,
        Reason::WrongProject,
        Reason::WrongId,
        Reason::BadOffset,
        Reason::Flash,
        Reason::Verify,
        Reason::TimedOut,
    ];
    for kind in [Kind::App, Kind::Fonts] {
        messages.push(FromDevice::Outcome(outcome(kind, Verdict::Written)));
        for reason in reasons {
            for verdict in [Verdict::Refused(reason), Verdict::Failed(reason)] {
                messages.push(FromDevice::Outcome(outcome(kind, verdict)));
            }
        }
    }
    for message in messages {
        assert_eq!(
            from_device(&encode(&message)).unwrap(),
            Read::Message(message)
        );
    }
}

#[test]
fn a_chunk_borrows_its_bytes_from_the_message() {
    let data = [3_u8; 100];
    let bytes = encode(&ToDevice::Chunk(Chunk {
        kind: Kind::App,
        id: 1,
        offset: 8,
        data: &data,
    }));
    let ToDevice::Chunk(chunk) = to_device_read(&bytes) else {
        panic!("not a chunk");
    };
    let range = bytes.as_ptr_range();
    assert_eq!(chunk.data, data);
    assert!(range.contains(&chunk.data.as_ptr()));
}

#[test]
fn encode_into_writes_what_encode_does() {
    let data = [1, 2, 3];
    let messages = [
        ToDevice::Offer(offer()),
        ToDevice::Chunk(Chunk {
            kind: Kind::Fonts,
            id: 2,
            offset: 3,
            data: &data,
        }),
    ];
    for message in messages {
        let want = encode(&message);
        let mut buf = vec![0xee; want.len() + 5];
        assert_eq!(encode_into(&message, &mut buf), Ok(want.len()));
        assert_eq!(&buf[..want.len()], want);
        assert_eq!(&buf[want.len()..], [0xee; 5], "nothing past the message");
        // Exactly full works; one byte short, or any shorter, does not.
        assert_eq!(
            encode_into(&message, &mut buf[..want.len()]),
            Ok(want.len())
        );
        for len in 0..want.len() {
            assert_eq!(
                encode_into(&message, &mut buf[..len]),
                Err(EncodeError::TooSmall),
                "{len} bytes"
            );
        }
    }
    let report = FromDevice::Report(report());
    let mut buf = [0; 64];
    let n = encode_into(&report, &mut buf).unwrap();
    assert_eq!(&buf[..n], encode(&report));
}

#[test]
fn a_message_the_wire_may_not_carry_is_not_written() {
    let big = vec![0; MAX_CHUNK as usize + 1];
    let at = |offset, data: &'static [u8]| Chunk {
        kind: Kind::App,
        id: 1,
        offset,
        data,
    };
    let bad_chunks = [
        ToDevice::Chunk(at(0, &[])),
        ToDevice::Chunk(Chunk {
            kind: Kind::App,
            id: 1,
            offset: 0,
            data: &big,
        }),
        ToDevice::Chunk(at(u32::MAX, &[1, 2])),
    ];
    let mut buf = vec![0; 2 * MAX_CHUNK as usize];
    for message in bad_chunks {
        assert_eq!(encode_into(&message, &mut buf), Err(EncodeError::Invalid));
    }
    for (offset, length) in [
        (0, 0),
        (0, MAX_CHUNK + 1),
        (u32::MAX, 1),
        (u32::MAX, u32::MAX),
    ] {
        let message = FromDevice::Want(Want {
            kind: Kind::App,
            id: 1,
            offset,
            length,
        });
        assert_eq!(encode_into(&message, &mut buf), Err(EncodeError::Invalid));
    }
}

#[test]
fn a_want_outside_the_limits_does_not_decode() {
    let want = |offset: u64, length: u64| {
        envelope(1, |e| {
            e.array(4)
                .unwrap()
                .u8(0)
                .unwrap()
                .u8(1)
                .unwrap()
                .u64(offset)
                .unwrap()
                .u64(length)
                .unwrap();
        })
    };
    let max = u64::from(MAX_CHUNK);
    assert!(matches!(
        from_device(&want(0, max)),
        Ok(Read::Message(FromDevice::Want(_)))
    ));
    assert!(from_device(&want(u64::from(u32::MAX) - max, max)).is_ok());
    for (offset, length) in [
        (0, 0),
        (0, max + 1),
        (0, u64::from(u32::MAX)),
        (u64::from(u32::MAX), 1),
        (u64::from(u32::MAX) - max + 1, max),
        // Does not fit a `u32`.
        (1 << 32, 1),
        (0, 1 << 32),
    ] {
        assert!(
            from_device(&want(offset, length)).is_err(),
            "offset {offset}, length {length}"
        );
    }
}

#[test]
fn a_chunk_outside_the_limits_does_not_decode() {
    let chunk = |offset: u64, data: &[u8]| {
        envelope(3, |e| {
            e.array(4)
                .unwrap()
                .u8(0)
                .unwrap()
                .u8(1)
                .unwrap()
                .u64(offset)
                .unwrap()
                .bytes(data)
                .unwrap();
        })
    };
    let max = MAX_CHUNK as usize;
    assert!(to_device(&chunk(0, &vec![0; max])).is_ok());
    assert!(to_device(&chunk(u32::MAX as u64 - max as u64, &vec![0; max])).is_ok());
    assert!(to_device(&chunk(0, &[])).is_err());
    assert!(to_device(&chunk(0, &vec![0; max + 1])).is_err());
    assert!(to_device(&chunk(u64::from(u32::MAX), &[1])).is_err());
    assert!(to_device(&chunk(1 << 32, &[1])).is_err());
    // The data is a byte string, not an array of numbers or text, and not in pieces.
    let wrong = envelope(3, |e| {
        e.array(4)
            .unwrap()
            .u8(0)
            .unwrap()
            .u8(1)
            .unwrap()
            .u8(0)
            .unwrap();
        e.str("abc").unwrap();
    });
    assert!(to_device(&wrong).is_err());
    let array = envelope(3, |e| {
        e.array(4)
            .unwrap()
            .u8(0)
            .unwrap()
            .u8(1)
            .unwrap()
            .u8(0)
            .unwrap();
        e.array(1).unwrap().u8(1).unwrap();
    });
    assert!(to_device(&array).is_err());
    let pieces = envelope(3, |e| {
        e.array(4)
            .unwrap()
            .u8(0)
            .unwrap()
            .u8(1)
            .unwrap()
            .u8(0)
            .unwrap();
        e.begin_bytes().unwrap().bytes(&[1]).unwrap().end().unwrap();
    });
    assert!(to_device(&pieces).is_err());
}

#[test]
fn an_unknown_kind_or_reason_is_an_error() {
    let offer = |kind: u8| {
        envelope(2, |e| {
            e.array(3)
                .unwrap()
                .u8(kind)
                .unwrap()
                .u8(1)
                .unwrap()
                .u8(1)
                .unwrap();
        })
    };
    assert!(to_device(&offer(1)).is_ok());
    assert!(to_device(&offer(2)).is_err());
    let failed = |reason: u8| {
        envelope(2, |e| {
            e.array(4)
                .unwrap()
                .u8(0)
                .unwrap()
                .u8(1)
                .unwrap()
                .u8(2)
                .unwrap()
                .u8(reason)
                .unwrap();
        })
    };
    assert!(from_device(&failed(8)).is_ok());
    assert!(from_device(&failed(9)).is_err());
}

#[test]
fn an_outcome_has_a_reason_exactly_when_it_did_not_succeed() {
    let outcome = |status: u8, reason: Option<u8>| {
        envelope(2, |e| {
            e.array(if reason.is_some() { 4 } else { 3 })
                .unwrap()
                .u8(0)
                .unwrap()
                .u8(1)
                .unwrap()
                .u8(status)
                .unwrap();
            if let Some(reason) = reason {
                e.u8(reason).unwrap();
            }
        })
    };
    assert!(from_device(&outcome(0, None)).is_ok());
    assert!(from_device(&outcome(1, Some(0))).is_ok());
    assert!(from_device(&outcome(2, Some(0))).is_ok());
    assert!(from_device(&outcome(0, Some(0))).is_err());
    assert!(from_device(&outcome(1, None)).is_err());
    assert!(from_device(&outcome(2, None)).is_err());
    assert!(from_device(&outcome(3, None)).is_err());
}

#[test]
fn a_report_that_is_not_whole_does_not_decode() {
    let good = encode(&FromDevice::Report(report()));
    assert!(from_device(&good).is_ok());
    // Every strict prefix is cut short, and none reads as a message.
    for len in 0..good.len() {
        assert!(
            !matches!(from_device(&good[..len]), Ok(Read::Message(_))),
            "{len} bytes"
        );
    }
    // A required field missing, a flag that is a number, a slot that is text.
    let report = |fields: usize, in_use: bool, slot: bool| {
        envelope(0, |e| {
            e.array(fields as u64).unwrap();
            if slot {
                e.u8(1).unwrap();
            } else {
                e.str("ota_1").unwrap();
            }
            e.u8(1)
                .unwrap()
                .u8(1)
                .unwrap()
                .u8(2)
                .unwrap()
                .null()
                .unwrap();
            if in_use {
                e.bool(true).unwrap();
            } else {
                e.u8(1).unwrap();
            }
            e.null().unwrap();
        })
    };
    assert!(from_device(&report(7, true, true)).is_ok());
    assert!(from_device(&report(5, true, true)).is_err());
    assert!(from_device(&report(7, false, true)).is_err());
    assert!(from_device(&report(7, true, false)).is_err());
}

#[test]
fn a_family_does_not_read_the_others_types() {
    // Type 3 is a chunk to the device and nothing from it; type 0 is a state to it and a
    // report from it.
    let chunk = encode(&ToDevice::Chunk(Chunk {
        kind: Kind::App,
        id: 1,
        offset: 0,
        data: &[1],
    }));
    assert_eq!(from_device(&chunk).unwrap(), Read::Unknown);
    let report = encode(&FromDevice::Report(report()));
    assert!(to_device(&report).is_err());
}

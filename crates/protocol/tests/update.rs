use minicbor::Encoder;
use protocol::{
    AppSlot, Battery, CURRENT, Chunk, EncodeError, FromDevice, Held, Id, Invalid, Kind, MAX_CHUNK,
    Offer, Outcome, Read, Reason, Report, SlotState, Tag, ToDevice, Using, Verdict, Want, Why,
    decode, encode, encode_into, is_chunk,
};

/// An id of 16 bytes that all are `n`.
fn id(n: u8) -> Id {
    Id::new([n; 16])
}

fn tag(text: &str) -> Tag {
    Tag::new(text).unwrap()
}

fn report() -> Report {
    Report {
        slot: AppSlot::Ota1,
        state: SlotState::Pending,
        app: id(1),
        locale: Held::Header {
            format: 1,
            tag: tag("pt-BR"),
            id: id(2),
        },
        using: Using::BuiltIn(Why::Guard),
        battery: Some(Battery {
            percent: 40,
            charging: true,
        }),
    }
}

fn offer() -> Offer {
    Offer {
        kind: Kind::App,
        id: id(7),
        size: 4_000_000,
    }
}

fn want() -> Want {
    Want {
        kind: Kind::Locale,
        offset: 4_096,
        length: 4_096,
    }
}

fn outcome(kind: Kind, verdict: Verdict) -> Outcome {
    Outcome {
        kind,
        id: id(5),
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

/// The CBOR of an id: a byte string of 16 bytes, all `n`.
fn id_bytes(n: u8) -> Vec<u8> {
    let mut out = vec![0x50];
    out.extend([n; 16]);
    out
}

/// The pieces, one after the other.
fn cat(pieces: &[&[u8]]) -> Vec<u8> {
    pieces.concat()
}

#[test]
fn messages_have_the_bytes_the_wire_pins() {
    let data = [0xaa, 0xbb, 0xcc];
    let chunk = Chunk {
        kind: Kind::App,
        offset: 0,
        data: &data,
    };
    let sent: [(ToDevice, Vec<u8>); 2] = [
        (
            ToDevice::Offer(offer()),
            cat(&[
                &[0x84, 1, 0, 2, 0x83, 0],
                &id_bytes(7),
                &[0x1a, 0, 0x3d, 9, 0],
            ]),
        ),
        (
            ToDevice::Chunk(chunk),
            vec![0x84, 1, 0, 3, 0x83, 0, 0, 0x43, 0xaa, 0xbb, 0xcc],
        ),
    ];
    for (message, bytes) in sent {
        assert_eq!(encode(&message), bytes);
        assert_eq!(to_device_read(&bytes), message);
    }
    let report_bytes = cat(&[
        &[0x84, 1, 0, 0, 0x86, 1, 1],
        &id_bytes(1),
        // Held::Header: variant 2, then format 1, the tag "pt-BR", the id.
        &[0x82, 2, 0x83, 1, 0x65, b'p', b't', b'-', b'B', b'R'],
        &id_bytes(2),
        // Using::BuiltIn(Guard): variant 1, then reason 4.
        &[0x82, 1, 0x81, 4],
        // Battery: 40 %, charging.
        &[0x82, 0x18, 40, 0xf5],
    ]);
    let heard: [(FromDevice, Vec<u8>); 5] = [
        (FromDevice::Report(report()), report_bytes),
        (
            FromDevice::Want(want()),
            vec![0x84, 1, 0, 1, 0x83, 1, 0x19, 0x10, 0, 0x19, 0x10, 0],
        ),
        (
            FromDevice::Outcome(outcome(Kind::App, Verdict::Written)),
            cat(&[&[0x84, 1, 0, 2, 0x83, 0], &id_bytes(5), &[0]]),
        ),
        (
            FromDevice::Outcome(outcome(Kind::Locale, Verdict::Refused(Reason::Pending))),
            cat(&[&[0x84, 1, 0, 2, 0x84, 1], &id_bytes(5), &[1, 0]]),
        ),
        (
            FromDevice::Outcome(outcome(Kind::App, Verdict::Failed(Reason::Verify))),
            cat(&[&[0x84, 1, 0, 2, 0x84, 0], &id_bytes(5), &[2, 7]]),
        ),
    ];
    for (message, bytes) in heard {
        assert_eq!(encode(&message), bytes);
        assert_eq!(from_device(&bytes).unwrap(), Read::Message(message));
    }
    // A reason that is new, and an empty locale, built-in-free, with no battery.
    let low = outcome(Kind::App, Verdict::Refused(Reason::LowBattery));
    assert_eq!(
        encode(&FromDevice::Outcome(low)),
        cat(&[&[0x84, 1, 0, 2, 0x84, 0], &id_bytes(5), &[1, 0x0b]])
    );
    let bare = Report {
        locale: Held::Empty,
        using: Using::Pack,
        battery: None,
        ..report()
    };
    assert_eq!(
        encode(&FromDevice::Report(bare)),
        cat(&[
            &[0x84, 1, 0, 0, 0x85, 1, 1],
            &id_bytes(1),
            // A variant with nothing in it is `[n, []]`, and an absent battery is not sent.
            &[0x82, 0, 0x80, 0x82, 0, 0x80],
        ])
    );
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
            kind: Kind::Locale,
            offset: u32::MAX - 1,
            data: &data[..1],
        },
        Chunk {
            kind: Kind::App,
            offset: 0,
            data: &data,
        },
    ];
    for chunk in chunks {
        let message = ToDevice::Chunk(chunk);
        assert_eq!(to_device_read(&encode(&message)), message);
    }
    for kind in [Kind::App, Kind::Locale] {
        for size in [1, u32::MAX] {
            let message = ToDevice::Offer(Offer {
                kind,
                id: id(9),
                size,
            });
            assert_eq!(to_device_read(&encode(&message)), message);
        }
    }
    let mut messages = vec![];
    let held = [
        Held::Empty,
        Held::Invalid(Invalid::Short),
        Held::Invalid(Invalid::Hash),
        Held::Invalid(Invalid::Entry),
        Held::Header {
            format: 1,
            tag: tag("en"),
            id: id(0),
        },
        Held::Header {
            format: u16::MAX,
            tag: tag("0123456789abcdef"),
            id: id(0xff),
        },
        Held::Header {
            format: 0,
            tag: tag(""),
            id: id(3),
        },
    ];
    let whys = [
        Why::NoPack,
        Why::Format,
        Why::MissingFont,
        Why::BadFont,
        Why::Guard,
        Why::Updating,
        Why::NotSettled,
    ];
    let using = whys
        .into_iter()
        .map(Using::BuiltIn)
        .chain([Using::Pack])
        .collect::<Vec<_>>();
    let batteries = [
        None,
        Some(Battery {
            percent: 0,
            charging: false,
        }),
        Some(Battery {
            percent: 100,
            charging: true,
        }),
    ];
    for slot in [AppSlot::Ota0, AppSlot::Ota1] {
        for state in [
            SlotState::Confirmed,
            SlotState::Pending,
            SlotState::NoRollbackState,
        ] {
            for locale in held {
                for using in &using {
                    for battery in batteries {
                        messages.push(FromDevice::Report(Report {
                            slot,
                            state,
                            app: id(0xaa),
                            locale,
                            using: *using,
                            battery,
                        }));
                    }
                }
            }
        }
    }
    for (offset, length) in [(0, 1), (u32::MAX - MAX_CHUNK, MAX_CHUNK), (5, 4096)] {
        messages.push(FromDevice::Want(Want {
            kind: Kind::App,
            offset,
            length,
        }));
    }
    let reasons = [
        Reason::Pending,
        Reason::TooLarge,
        Reason::AlreadyHere,
        Reason::WrongProject,
        Reason::WrongId,
        Reason::BadChunk,
        Reason::Flash,
        Reason::Verify,
        Reason::TimedOut,
        Reason::Unreadable,
        Reason::Unsigned,
        Reason::LowBattery,
        Reason::Superseded,
    ];
    for kind in [Kind::App, Kind::Locale] {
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
            kind: Kind::Locale,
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
        offset,
        data,
    };
    let bad_chunks = [
        ToDevice::Chunk(at(0, &[])),
        ToDevice::Chunk(Chunk {
            kind: Kind::App,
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
            e.array(3)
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
fn a_chunk_is_told_by_its_envelope_whether_or_not_its_body_decodes() {
    let body = |e: &mut Encoder<&mut Vec<u8>>| {
        e.array(3)
            .unwrap()
            .u8(1)
            .unwrap()
            .u8(0)
            .unwrap()
            .bytes(&[])
            .unwrap();
    };
    let empty = envelope(3, body);
    assert!(to_device(&empty).is_err());
    assert!(is_chunk(&empty));
    let garbage = envelope(3, |e| {
        e.str("x").unwrap();
    });
    assert!(is_chunk(&garbage));

    let offer = encode(&ToDevice::Offer(Offer {
        kind: Kind::App,
        id: Id::new([1; 16]),
        size: 1,
    }));
    assert!(!is_chunk(&offer));
    assert!(!is_chunk(&[]));
    assert!(!is_chunk(&[0xff, 0x03]));
    // Another major is not read, so its type means nothing here.
    let mut other = Vec::new();
    Encoder::new(&mut other)
        .array(4)
        .unwrap()
        .u16(CURRENT.major + 1)
        .unwrap()
        .u16(0)
        .unwrap()
        .u64(3)
        .unwrap()
        .u8(0)
        .unwrap();
    assert!(!is_chunk(&other));
}

#[test]
fn a_chunk_outside_the_limits_does_not_decode() {
    let chunk = |offset: u64, data: &[u8]| {
        envelope(3, |e| {
            e.array(3)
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
        e.array(3).unwrap().u8(1).unwrap().u8(0).unwrap();
        e.str("abc").unwrap();
    });
    assert!(to_device(&wrong).is_err());
    let array = envelope(3, |e| {
        e.array(3).unwrap().u8(1).unwrap().u8(0).unwrap();
        e.array(1).unwrap().u8(1).unwrap();
    });
    assert!(to_device(&array).is_err());
    let pieces = envelope(3, |e| {
        e.array(3).unwrap().u8(1).unwrap().u8(0).unwrap();
        e.begin_bytes().unwrap().bytes(&[1]).unwrap().end().unwrap();
    });
    assert!(to_device(&pieces).is_err());
}

/// An id of `len` bytes, as CBOR.
fn id_of_len(e: &mut Encoder<&mut Vec<u8>>, len: usize) {
    e.bytes(&vec![1; len]).unwrap();
}

#[test]
fn an_unknown_kind_or_reason_is_an_error() {
    let offer = |kind: u8| {
        envelope(2, |e| {
            e.array(3).unwrap().u8(kind).unwrap();
            id_of_len(e, 16);
            e.u8(1).unwrap();
        })
    };
    assert!(to_device(&offer(1)).is_ok());
    assert!(to_device(&offer(2)).is_err());
    let failed = |reason: u8| {
        envelope(2, |e| {
            e.array(4).unwrap().u8(0).unwrap();
            id_of_len(e, 16);
            e.u8(2).unwrap().u8(reason).unwrap();
        })
    };
    assert!(from_device(&failed(12)).is_ok());
    assert!(from_device(&failed(13)).is_err());
}

#[test]
fn an_offer_of_no_bytes_is_not_an_offer() {
    let sized = |size: u64| {
        envelope(2, |e| {
            e.array(3).unwrap().u8(0).unwrap();
            id_of_len(e, 16);
            e.u64(size).unwrap();
        })
    };
    assert!(to_device(&sized(1)).is_ok());
    assert!(to_device(&sized(0)).is_err());
    assert!(to_device(&sized(1 << 32)).is_err());
    let empty = ToDevice::Offer(Offer { size: 0, ..offer() });
    assert_eq!(encode_into(&empty, &mut [0; 64]), Err(EncodeError::Invalid));
}

#[test]
fn an_id_is_exactly_16_bytes() {
    let offer = |len: usize| {
        envelope(2, |e| {
            e.array(3).unwrap().u8(0).unwrap();
            id_of_len(e, len);
            e.u8(1).unwrap();
        })
    };
    for len in [0, 1, 8, 15, 17, 32] {
        assert!(to_device(&offer(len)).is_err(), "{len} bytes");
    }
    assert!(to_device(&offer(16)).is_ok());
    // Text of 16 characters, an array of numbers and pieces of a byte string are no ids.
    let other = |put: fn(&mut Encoder<&mut Vec<u8>>)| {
        envelope(2, |e| {
            e.array(3).unwrap().u8(0).unwrap();
            put(e);
            e.u8(1).unwrap();
        })
    };
    assert!(to_device(&other(|e| drop(e.str("0123456789abcdef")))).is_err());
    assert!(to_device(&other(|e| drop(e.array(0)))).is_err());
    assert!(
        to_device(&other(|e| {
            e.begin_bytes()
                .unwrap()
                .bytes(&[1; 16])
                .unwrap()
                .end()
                .unwrap();
        }))
        .is_err()
    );
}

#[test]
fn an_outcome_has_a_reason_exactly_when_it_did_not_succeed() {
    let outcome = |status: u8, reason: Option<u8>| {
        envelope(2, |e| {
            e.array(if reason.is_some() { 4 } else { 3 })
                .unwrap()
                .u8(0)
                .unwrap();
            id_of_len(e, 16);
            e.u8(status).unwrap();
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
    // A required field missing, a slot that is text, an app id of 8 bytes.
    let report = |fields: u64, slot: bool, app_len: usize| {
        envelope(0, |e| {
            e.array(fields).unwrap();
            if slot {
                e.u8(1).unwrap();
            } else {
                e.str("ota_1").unwrap();
            }
            e.u8(1).unwrap();
            id_of_len(e, app_len);
            // Locale empty, using the pack.
            e.array(2).unwrap().u8(0).unwrap().array(0).unwrap();
            e.array(2).unwrap().u8(0).unwrap().array(0).unwrap();
        })
    };
    assert!(from_device(&report(5, true, 16)).is_ok());
    assert!(from_device(&report(4, true, 16)).is_err());
    assert!(from_device(&report(5, false, 16)).is_err());
    assert!(from_device(&report(5, true, 8)).is_err());
}

#[test]
fn a_tag_is_at_most_16_bytes_of_text() {
    assert!(Tag::new("0123456789abcdef").is_some());
    assert!(Tag::new("0123456789abcdefg").is_none());
    assert_eq!(tag("pt-BR").as_str(), "pt-BR");
    let held = |put: fn(&mut Encoder<&mut Vec<u8>>)| {
        envelope(0, |e| {
            e.array(5).unwrap().u8(0).unwrap().u8(0).unwrap();
            id_of_len(e, 16);
            e.array(2)
                .unwrap()
                .u8(2)
                .unwrap()
                .array(3)
                .unwrap()
                .u8(1)
                .unwrap();
            put(e);
            id_of_len(e, 16);
            e.array(2).unwrap().u8(0).unwrap().array(0).unwrap();
        })
    };
    assert!(from_device(&held(|e| drop(e.str("0123456789abcdef")))).is_ok());
    assert!(from_device(&held(|e| drop(e.str("0123456789abcdefg")))).is_err());
    assert!(from_device(&held(|e| drop(e.bytes(b"en")))).is_err());
}

#[test]
fn a_battery_level_is_at_most_100() {
    let report = |percent: u8| {
        envelope(0, |e| {
            e.array(6).unwrap().u8(0).unwrap().u8(0).unwrap();
            id_of_len(e, 16);
            e.array(2).unwrap().u8(0).unwrap().array(0).unwrap();
            e.array(2).unwrap().u8(0).unwrap().array(0).unwrap();
            e.array(2)
                .unwrap()
                .u8(percent)
                .unwrap()
                .bool(false)
                .unwrap();
        })
    };
    assert!(from_device(&report(100)).is_ok());
    assert!(from_device(&report(101)).is_err());
}

#[test]
fn a_family_does_not_read_the_others_types() {
    // Type 3 is a chunk to the device and nothing from it; type 0 is a state to it and a
    // report from it.
    let chunk = encode(&ToDevice::Chunk(Chunk {
        kind: Kind::App,
        offset: 0,
        data: &[1],
    }));
    assert_eq!(from_device(&chunk).unwrap(), Read::Unknown);
    let report = encode(&FromDevice::Report(report()));
    assert!(to_device(&report).is_err());
}

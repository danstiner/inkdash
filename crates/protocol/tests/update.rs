use minicbor::Encoder;
use protocol::{
    ActResult, Acted, AppSlot, Battery, CHUNK, CURRENT, Chunk, EncodeError, FromDevice, Held, Id,
    Invalid, Kind, Offer, Outcome, Read, Reason, Report, SlotState, Tag, ToDevice, Using, Verdict,
    Want, Why, decode, encode, encode_into, is_chunk,
};

/// A battery on a charger, with the charge if the device can tell it.
fn plugged_in(soc: Option<u8>) -> Battery {
    Battery {
        soc,
        plugged_in: true,
    }
}

/// A battery the device runs from, with the charge if the device can tell it.
fn unplugged(soc: Option<u8>) -> Battery {
    Battery {
        soc,
        plugged_in: false,
    }
}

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
        battery: None,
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
        index: 1,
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

fn from_device(bytes: &[u8]) -> Result<Read<FromDevice<'_>>, protocol::Error> {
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
        index: 0,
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
        &[0x84, 1, 0, 0, 0x85, 1, 1],
        &id_bytes(1),
        // Held::Header: variant 2, then format 1, the tag "pt-BR", the id.
        &[0x82, 2, 0x83, 1, 0x65, b'p', b't', b'-', b'B', b'R'],
        &id_bytes(2),
        // Using::BuiltIn(Guard): variant 1, then reason 4. With no battery there is no sixth
        // item, so the bytes are what firmware without a battery sent.
        &[0x82, 1, 0x81, 4],
    ]);
    let heard: [(FromDevice, Vec<u8>); 5] = [
        (FromDevice::Report(report()), report_bytes),
        (FromDevice::Want(want()), vec![0x84, 1, 0, 1, 0x82, 1, 1]),
        (
            FromDevice::Outcome(outcome(Kind::App, Verdict::Written)),
            cat(&[&[0x84, 1, 0, 2, 0x83, 0], &id_bytes(5), &[0]]),
        ),
        (
            FromDevice::Outcome(outcome(Kind::Locale, Verdict::Refused(Reason::TooLarge))),
            cat(&[&[0x84, 1, 0, 2, 0x84, 1], &id_bytes(5), &[1, 1]]),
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
    // The highest reason index, `Unsupported`; and 0 and 11, removed reasons, are not read.
    let highest = outcome(Kind::App, Verdict::Refused(Reason::Unsupported));
    assert_eq!(
        encode(&FromDevice::Outcome(highest)),
        cat(&[&[0x84, 1, 0, 2, 0x84, 0], &id_bytes(5), &[1, 0x0d]])
    );
    for removed in [0, 0x0b] {
        let bytes = cat(&[&[0x84, 1, 0, 2, 0x84, 0], &id_bytes(5), &[1, removed]]);
        assert!(from_device(&bytes).is_err(), "reason {removed} is removed");
    }
    // An empty locale, built-in-free.
    let bare = Report {
        locale: Held::Empty,
        using: Using::Pack,
        ..report()
    };
    assert_eq!(
        encode(&FromDevice::Report(bare)),
        cat(&[
            &[0x84, 1, 0, 0, 0x85, 1, 1],
            &id_bytes(1),
            // A variant with nothing in it is `[n, []]`.
            &[0x82, 0, 0x80, 0x82, 0, 0x80],
        ])
    );
    // The battery is one number: the charge in the low seven bits, 127 for a charge the device
    // cannot tell, and bit 7 set while plugged in.
    for (battery, item) in [
        (unplugged(Some(5)), &[0x05][..]),
        // 24 and over do not fit in the byte of a small number, so they take a second.
        (unplugged(Some(72)), &[0x18, 0x48][..]),
        (unplugged(Some(100)), &[0x18, 0x64][..]),
        (unplugged(None), &[0x18, 0x7f][..]),
        (plugged_in(None), &[0x18, 0xff][..]),
        (plugged_in(Some(0)), &[0x18, 0x80][..]),
        (plugged_in(Some(72)), &[0x18, 0xc8][..]),
    ] {
        let report = Report {
            battery: Some(battery),
            ..bare
        };
        let bytes = cat(&[
            &[0x84, 1, 0, 0, 0x86, 1, 1],
            &id_bytes(1),
            &[0x82, 0, 0x80, 0x82, 0, 0x80],
            item,
        ]);
        assert_eq!(encode(&FromDevice::Report(report)), bytes);
        assert_eq!(
            from_device(&bytes).unwrap(),
            Read::Message(FromDevice::Report(report))
        );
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
    let data = vec![7; CHUNK as usize];
    let chunks = [
        Chunk {
            kind: Kind::Locale,
            index: u32::MAX / CHUNK,
            data: &data[..1],
        },
        Chunk {
            kind: Kind::App,
            index: 0,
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
        Held::Checking,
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
    let mut batteries = vec![None];
    for soc in [
        None,
        Some(0),
        Some(1),
        Some(23),
        Some(24),
        Some(72),
        Some(100),
    ] {
        batteries.push(Some(plugged_in(soc)));
        batteries.push(Some(unplugged(soc)));
    }
    for slot in [AppSlot::Ota0, AppSlot::Ota1] {
        for state in [
            SlotState::Confirmed,
            SlotState::Pending,
            SlotState::NoRollbackState,
        ] {
            for locale in held {
                for using in &using {
                    for battery in &batteries {
                        messages.push(FromDevice::Report(Report {
                            slot,
                            state,
                            app: id(0xaa),
                            locale,
                            using: *using,
                            battery: *battery,
                        }));
                    }
                }
            }
        }
    }
    for index in [0, 5, u32::MAX / CHUNK] {
        messages.push(FromDevice::Want(Want {
            kind: Kind::App,
            index,
        }));
    }
    let reasons = [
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
        Reason::Protocol,
        Reason::Unsupported,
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
        index: 8,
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
            index: 3,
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
    let big = vec![0; CHUNK as usize + 1];
    let at = |index, data: &'static [u8]| Chunk {
        kind: Kind::App,
        index,
        data,
    };
    let bad_chunks = [
        ToDevice::Chunk(at(0, &[])),
        ToDevice::Chunk(Chunk {
            kind: Kind::App,
            index: 0,
            data: &big,
        }),
        ToDevice::Chunk(at(u32::MAX / CHUNK + 1, &[1, 2])),
    ];
    let mut buf = vec![0; 2 * CHUNK as usize];
    for message in bad_chunks {
        assert_eq!(encode_into(&message, &mut buf), Err(EncodeError::Invalid));
    }
    let message = FromDevice::Want(Want {
        kind: Kind::App,
        index: u32::MAX / CHUNK + 1,
    });
    assert_eq!(encode_into(&message, &mut buf), Err(EncodeError::Invalid));
}

#[test]
fn a_want_outside_the_limits_does_not_decode() {
    let want = |index: u64| {
        envelope(1, |e| {
            e.array(2).unwrap().u8(1).unwrap().u64(index).unwrap();
        })
    };
    let last = u64::from(u32::MAX / CHUNK);
    for index in [0, 1, last] {
        assert!(matches!(
            from_device(&want(index)),
            Ok(Read::Message(FromDevice::Want(_)))
        ));
    }
    // Starts past `u32`, or does not fit one.
    for index in [last + 1, u64::from(u32::MAX), 1 << 32] {
        assert!(from_device(&want(index)).is_err(), "index {index}");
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
    let chunk = |index: u64, data: &[u8]| {
        envelope(3, |e| {
            e.array(3)
                .unwrap()
                .u8(1)
                .unwrap()
                .u64(index)
                .unwrap()
                .bytes(data)
                .unwrap();
        })
    };
    let max = CHUNK as usize;
    assert!(to_device(&chunk(0, &vec![0; max])).is_ok());
    let last = u64::from(u32::MAX / CHUNK);
    assert!(to_device(&chunk(last, &vec![0; max])).is_ok());
    assert!(to_device(&chunk(0, &[])).is_err());
    assert!(to_device(&chunk(0, &vec![0; max + 1])).is_err());
    assert!(to_device(&chunk(last + 1, &[1])).is_err());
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
    assert!(from_device(&failed(13)).is_ok());
    assert!(from_device(&failed(14)).is_err());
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
    assert!(from_device(&outcome(1, Some(1))).is_ok());
    assert!(from_device(&outcome(2, Some(1))).is_ok());
    assert!(from_device(&outcome(0, Some(1))).is_err());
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

/// A tag is logged as it is, so it holds no line break, space, escape or other text a log
/// could be forged with.
#[test]
fn a_tag_is_ascii_letters_digits_and_hyphens() {
    for ok in ["", "en", "pt-BR", "zh-Hant-TW", "es-419"] {
        assert!(Tag::new(ok).is_some(), "{ok}");
    }
    for bad in [
        "en\nINFO forged",
        "en US",
        "en_US",
        "\u{1b}[31m",
        "\0",
        "caf\u{e9}",
        "\u{202e}en",
        "en.",
    ] {
        assert!(Tag::new(bad).is_none(), "{bad:?}");
    }
    let held = |tag: &str| {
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
                .unwrap()
                .str(tag)
                .unwrap();
            id_of_len(e, 16);
            e.array(2).unwrap().u8(0).unwrap().array(0).unwrap();
        })
    };
    assert!(from_device(&held("pt-BR")).is_ok());
    assert!(from_device(&held("en\nINFO forged")).is_err());
    assert!(from_device(&held("a b")).is_err());
}

#[test]
fn a_report_reads_as_one_plain_line() {
    let pack = Report {
        slot: AppSlot::Ota0,
        state: SlotState::Confirmed,
        app: id(0xc5),
        locale: Held::Header {
            format: 1,
            tag: tag("en"),
            id: id(0x9f),
        },
        using: Using::Pack,
        battery: None,
    };
    assert_eq!(
        pack.to_string(),
        "app c5c5c5c5c5c5c5c5 on ota_0, confirmed; locale en format 1 9f9f9f9f9f9f9f9f, in use"
    );
    let built_in = Report {
        locale: Held::Checking,
        using: Using::BuiltIn(Why::NotSettled),
        state: SlotState::NoRollbackState,
        ..pack
    };
    assert_eq!(
        built_in.to_string(),
        "app c5c5c5c5c5c5c5c5 on ota_0, no rollback state; \
         locale built-in (not settled), partition holds a pack still being checked"
    );
}

#[test]
fn a_family_does_not_read_the_others_types() {
    // Type 5 is the answer to an action to the device and nothing from it; type 0 is a state
    // to it and a report from it.
    let acted = encode(&ToDevice::Acted(Acted {
        seq: 1,
        result: ActResult::Done,
    }));
    assert_eq!(from_device(&acted).unwrap(), Read::Unknown);
    let report = encode(&FromDevice::Report(report()));
    assert!(to_device(&report).is_err());
}

/// The report as firmware without a battery wrote it and the add-on before it read it: five
/// items, and any more skipped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, minicbor::Encode, minicbor::Decode)]
struct ReportWithoutBattery {
    #[n(0)]
    slot: AppSlot,
    #[n(1)]
    state: SlotState,
    #[n(2)]
    app: Id,
    #[n(3)]
    locale: Held,
    #[n(4)]
    using: Using,
}

fn without_battery(r: Report) -> ReportWithoutBattery {
    ReportWithoutBattery {
        slot: r.slot,
        state: r.state,
        app: r.app,
        locale: r.locale,
        using: r.using,
    }
}

#[test]
fn a_report_from_firmware_without_a_battery_reads_with_none() {
    let old = envelope(0, |e| {
        e.encode(without_battery(report())).unwrap();
    });
    // The five items as an old device wrote them, pinned.
    assert_eq!(&old[..7], &[0x84, 1, 0, 0, 0x85, 1, 1]);
    assert_eq!(old, encode(&FromDevice::Report(report())));
    assert_eq!(
        from_device(&old).unwrap(),
        Read::Message(FromDevice::Report(report()))
    );
}

#[test]
fn a_report_with_a_battery_reads_in_the_add_on_before_it() {
    let batteries = [None, Some(plugged_in(None)), Some(unplugged(Some(72)))];
    for battery in batteries {
        let new = encode(&FromDevice::Report(Report {
            battery,
            ..report()
        }));
        // The old reader's struct stops at five items and skips the sixth.
        let mut d = minicbor::Decoder::new(&new);
        d.array().unwrap();
        d.skip().unwrap();
        d.skip().unwrap();
        d.skip().unwrap();
        let read: ReportWithoutBattery = d.decode().unwrap();
        assert_eq!(read, without_battery(report()));
        assert_eq!(d.position(), new.len());
    }
}

/// A report whose battery item is written by `battery`, then an item of a later build.
fn report_with_battery(battery: impl FnOnce(&mut Encoder<&mut Vec<u8>>)) -> Vec<u8> {
    envelope(0, |e| {
        e.array(7).unwrap();
        e.encode(AppSlot::Ota1).unwrap();
        e.encode(SlotState::Pending).unwrap();
        e.encode(id(1)).unwrap();
        e.encode(report().locale).unwrap();
        e.encode(report().using).unwrap();
        battery(e);
        e.str("later").unwrap();
    })
}

fn battery_read(bytes: &[u8]) -> Option<Battery> {
    let Ok(Read::Message(FromDevice::Report(read))) = from_device(bytes) else {
        panic!("a report with a battery this build cannot read does not read");
    };
    assert_eq!(read.slot, AppSlot::Ota1);
    assert_eq!(read.state, SlotState::Pending);
    assert_eq!(read.locale, report().locale);
    assert_eq!(read.using, report().using);
    read.battery
}

#[test]
fn a_battery_code_reads_as_the_charge_and_bit_7_as_plugged_in() {
    let code = |number: u64| report_with_battery(|e| drop(e.u64(number)));
    for soc in [0, 1, 72, 100] {
        assert_eq!(battery_read(&code(soc)), Some(unplugged(Some(soc as u8))));
        assert_eq!(
            battery_read(&code(0x80 | soc)),
            Some(plugged_in(Some(soc as u8)))
        );
    }
    assert_eq!(battery_read(&code(127)), Some(unplugged(None)));
    assert_eq!(battery_read(&code(255)), Some(plugged_in(None)));
}

#[test]
fn a_charge_code_this_build_does_not_know_reads_as_no_charge_and_keeps_bit_7() {
    let code = |number: u64| report_with_battery(|e| drop(e.u64(number)));
    for spare in [101, 126] {
        assert_eq!(battery_read(&code(spare)), Some(unplugged(None)));
        assert_eq!(battery_read(&code(0x80 | spare)), Some(plugged_in(None)));
    }
}

#[test]
fn a_battery_number_past_one_byte_reads_as_none() {
    let code = |number: u64| report_with_battery(|e| drop(e.u64(number)));
    for unknown in [256, u64::MAX] {
        assert_eq!(battery_read(&code(unknown)), None, "code {unknown}");
    }
}

#[test]
fn a_battery_that_is_not_a_small_number_reads_as_none() {
    let items: [fn(&mut Encoder<&mut Vec<u8>>); 4] = [
        |e| drop(e.i8(-1)),
        |e| drop(e.str("72")),
        |e| drop(e.array(1).and_then(|e| e.u8(72))),
        |e| drop(e.null()),
    ];
    for item in items {
        assert_eq!(battery_read(&report_with_battery(item)), None);
    }
}

#[test]
fn a_charge_over_100_does_not_encode() {
    for battery in [
        unplugged(Some(101)),
        plugged_in(Some(101)),
        unplugged(Some(127)),
        unplugged(Some(0x80 | 72)),
    ] {
        let report = Report {
            battery: Some(battery),
            ..report()
        };
        assert_eq!(
            encode_into(&FromDevice::Report(report), &mut [0; 128]),
            Err(EncodeError::Invalid)
        );
    }
}

#[test]
fn a_battery_reads_as_its_charge_and_whether_it_is_plugged_in() {
    assert_eq!(unplugged(Some(72)).to_string(), "battery 72 %");
    assert_eq!(unplugged(None).to_string(), "battery unknown");
    assert_eq!(plugged_in(None).to_string(), "battery plugged in");
    assert_eq!(plugged_in(Some(98)).to_string(), "battery 98 %, plugged in");
}

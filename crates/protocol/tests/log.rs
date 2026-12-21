use minicbor::Encoder;
use protocol::{
    EncodeError, FromDevice, LOG_MAX, Log, Logged, Read, Record, ToDevice, decode, encode,
    encode_into,
};

/// A record as the device encodes it: the level, the text's length, the text.
fn record(level: u8, text: &str) -> Vec<u8> {
    let mut bytes = vec![level, text.len() as u8];
    bytes.extend_from_slice(text.as_bytes());
    bytes
}

fn log(lines: &[u8]) -> Log<'_> {
    Log {
        store: 0xdead_beef,
        boot: 7,
        first: 40,
        lost: 3,
        lines,
    }
}

/// A `Log` as it is on the wire, with `lines` as they are, valid or not.
fn log_frame(lines: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    e.array(4)
        .unwrap()
        .u16(1)
        .unwrap()
        .u16(0)
        .unwrap()
        .u64(3)
        .unwrap();
    e.array(5).unwrap();
    e.u32(1)
        .unwrap()
        .u32(2)
        .unwrap()
        .u32(3)
        .unwrap()
        .u32(4)
        .unwrap();
    e.bytes(lines).unwrap();
    out
}

fn from_device(bytes: &[u8]) -> Result<Read<FromDevice<'_>>, protocol::Error> {
    decode(bytes)
}

#[test]
fn a_log_round_trips() {
    let lines = [record(2, "boot"), record(4, ""), record(3, "wifi up")].concat();
    let message = FromDevice::Log(log(&lines));
    let bytes = encode(&message);
    assert!(matches!(
        from_device(&bytes),
        Ok(Read::Message(m)) if m == message
    ));
    // The type, then the body: store, boot, first, lost, lines.
    assert_eq!(bytes[..4], [0x84, 1, 0, 3]);
}

#[test]
fn a_logged_round_trips() {
    let message = ToDevice::Logged(Logged {
        store: 0xdead_beef,
        next: 1234,
    });
    let bytes = encode(&message);
    assert!(matches!(
        decode::<ToDevice>(&bytes),
        Ok(Read::Message(m)) if m == message
    ));
    assert_eq!(bytes[..4], [0x84, 1, 0, 4]);
}

#[test]
fn the_records_are_walked_in_order_and_the_longest_walks() {
    let lines = [record(2, "boot"), record(4, ""), record(3, "wifi up")].concat();
    let records: Vec<_> = log(&lines).records().collect();
    assert_eq!(
        records,
        [
            Record {
                level: 2,
                text: b"boot"
            },
            Record {
                level: 4,
                text: b""
            },
            Record {
                level: 3,
                text: b"wifi up"
            },
        ]
    );
    {
        let text = "x".repeat(255);
        let lines = record(1, &text);
        let records: Vec<_> = log(&lines).records().collect();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].text.len(), 255);
    }
}

#[test]
fn an_empty_log_is_refused() {
    assert!(from_device(&log_frame(&[])).is_err());
    let mut buf = [0; 64];
    assert_eq!(
        encode_into(&FromDevice::Log(log(&[])), &mut buf),
        Err(EncodeError::Invalid)
    );
}

#[test]
fn a_log_numbered_past_the_last_number_is_refused() {
    let lines = [record(1, "a"), record(1, "b")].concat();
    let numbered = |first| Log {
        first,
        ..log(&lines)
    };
    let mut buf = [0; 64];
    // The number after the last line must fit, since a Logged names it: two lines from
    // u32::MAX - 2 leave u32::MAX as the next; from u32::MAX - 1 the next would run past it.
    assert!(encode_into(&FromDevice::Log(numbered(u32::MAX - 2)), &mut buf).is_ok());
    assert_eq!(
        encode_into(&FromDevice::Log(numbered(u32::MAX - 1)), &mut buf),
        Err(EncodeError::Invalid)
    );
}

#[test]
fn a_log_over_the_limit_is_refused() {
    // Whole records throughout: only the size is wrong.
    let lines = [0; LOG_MAX + 2];
    assert!(from_device(&log_frame(&lines)).is_err());
    let mut buf = vec![0; 8192];
    assert_eq!(
        encode_into(&FromDevice::Log(log(&lines)), &mut buf),
        Err(EncodeError::Invalid)
    );
    assert!(from_device(&log_frame(&lines[..LOG_MAX])).is_ok());
}

#[test]
fn a_log_with_a_record_that_does_not_fit_is_refused() {
    let whole = record(2, "boot");
    let malformed: [&[u8]; 4] = [
        // A level and no length.
        &[2],
        // A length past the end.
        &[2, 5, b'a', b'b'],
        // A whole record, then a part of one.
        &[2, 1, b'a', 3],
        &[2, 1, b'a', 3, 4, b'x'],
    ];
    for lines in malformed {
        assert!(from_device(&log_frame(lines)).is_err(), "{lines:?}");
        let mut buf = [0; 64];
        assert_eq!(
            encode_into(&FromDevice::Log(log(lines)), &mut buf),
            Err(EncodeError::Invalid)
        );
    }
    assert!(from_device(&log_frame(&whole)).is_ok());
}

#[test]
fn an_unchecked_log_walk_stops_at_a_record_that_does_not_fit() {
    let lines = Log {
        lines: &[2, 1, b'a', 9, 1],
        ..log(&[])
    };
    assert_eq!(lines.records().count(), 1);
}

use minicbor::Encoder;
use protocol::{
    Capture, Captured, EncodeError, FromDevice, PIECE_MAX, Part, REASON_MAX, Read, ToDevice,
    decode, encode, encode_into,
};

fn from_device(bytes: &[u8]) -> Result<Read<FromDevice<'_>>, protocol::Error> {
    decode(bytes)
}

fn captured(part: Part<'_>) -> FromDevice<'_> {
    FromDevice::Captured(Captured { id: 9, part })
}

/// A `Captured` as it is on the wire, with its part's fields written by `part`.
fn captured_frame(part: impl FnOnce(&mut Encoder<&mut Vec<u8>>)) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = Encoder::new(&mut out);
    e.array(4)
        .unwrap()
        .u16(1)
        .unwrap()
        .u16(0)
        .unwrap()
        .u64(4)
        .unwrap();
    e.array(2).unwrap().u32(9).unwrap();
    part(&mut e);
    out
}

fn piece_frame(piece: &[u8]) -> Vec<u8> {
    captured_frame(|e| {
        e.array(2).unwrap().u32(1).unwrap();
        e.array(1).unwrap().bytes(piece).unwrap();
    })
}

fn failed_frame(reason: &str) -> Vec<u8> {
    captured_frame(|e| {
        e.array(2).unwrap().u32(3).unwrap();
        e.array(1).unwrap().str(reason).unwrap();
    })
}

fn begin_frame(width: u16, height: u16, bytes: u32) -> Vec<u8> {
    captured_frame(|e| {
        e.array(2)
            .unwrap()
            .u32(0)
            .unwrap()
            .array(3)
            .unwrap()
            .u16(width)
            .unwrap()
            .u16(height)
            .unwrap()
            .u32(bytes)
            .unwrap();
    })
}

#[test]
fn a_capture_request_round_trips() {
    let message = ToDevice::Capture(Capture { id: 0xdead_beef });
    let bytes = encode(&message);
    assert!(matches!(
        decode::<ToDevice>(&bytes),
        Ok(Read::Message(m)) if m == message
    ));
    assert_eq!(bytes[..4], [0x84, 1, 0, 5]);
}

#[test]
fn every_part_round_trips() {
    let piece = [0x80, 7, 0, 255];
    let parts = [
        Part::Begin {
            width: 1872,
            height: 1404,
            bytes: 1_314_144,
        },
        Part::Piece(&piece),
        Part::End {
            pieces: 40,
            bytes: 1_314_144,
            hash: 0xcafe_f00d,
        },
        Part::Failed("the panel is busy"),
    ];
    for part in parts {
        let message = captured(part);
        let bytes = encode(&message);
        assert!(matches!(
            from_device(&bytes),
            Ok(Read::Message(m)) if m == message
        ));
        assert_eq!(bytes[..4], [0x84, 1, 0, 4]);
    }
}

#[test]
fn the_largest_piece_and_reason_are_carried() {
    let piece = [0; PIECE_MAX];
    let reason = "r".repeat(REASON_MAX);
    for message in [
        captured(Part::Piece(&piece)),
        captured(Part::Failed(&reason)),
    ] {
        let bytes = encode(&message);
        assert!(matches!(
            from_device(&bytes),
            Ok(Read::Message(m)) if m == message
        ));
    }
    assert!(from_device(&piece_frame(&piece)).is_ok());
    assert!(from_device(&failed_frame(&reason)).is_ok());
}

#[test]
fn an_empty_piece_is_refused() {
    assert!(from_device(&piece_frame(&[])).is_err());
    let mut buf = [0; 64];
    assert_eq!(
        encode_into(&captured(Part::Piece(&[])), &mut buf),
        Err(EncodeError::Invalid)
    );
}

#[test]
fn an_oversized_piece_is_refused() {
    let piece = [0; PIECE_MAX + 1];
    assert!(from_device(&piece_frame(&piece)).is_err());
    let mut buf = vec![0; 8192];
    assert_eq!(
        encode_into(&captured(Part::Piece(&piece)), &mut buf),
        Err(EncodeError::Invalid)
    );
}

#[test]
fn an_oversized_reason_is_refused() {
    let reason = "r".repeat(REASON_MAX + 1);
    assert!(from_device(&failed_frame(&reason)).is_err());
    let mut buf = [0; 256];
    assert_eq!(
        encode_into(&captured(Part::Failed(&reason)), &mut buf),
        Err(EncodeError::Invalid)
    );
}

#[test]
fn a_frame_of_no_size_is_refused() {
    let sizes = [(0, 1404, 10), (1872, 0, 10), (1872, 1404, 0)];
    for (width, height, bytes) in sizes {
        assert!(from_device(&begin_frame(width, height, bytes)).is_err());
        let mut buf = [0; 64];
        assert_eq!(
            encode_into(
                &captured(Part::Begin {
                    width,
                    height,
                    bytes
                }),
                &mut buf
            ),
            Err(EncodeError::Invalid)
        );
    }
    assert!(from_device(&begin_frame(1, 1, 1)).is_ok());
}

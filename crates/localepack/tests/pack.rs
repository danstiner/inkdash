use localepack::*;
use sha2::{Digest, Sha256 as Host};

fn sample() -> Vec<u8> {
    pack(
        "pt-BR",
        "v1.2.3",
        &[
            Font {
                name: "sans-400",
                bytes: b"abcde",
            },
            Font {
                name: "serif-700",
                bytes: b"xyz",
            },
        ],
        &[Some("Offline"), None, Some("Olá"), Some("")],
    )
    .unwrap()
}

/// Makes the hash right again after a field was rewritten, so only that field is wrong.
fn rehash(bytes: &mut [u8]) {
    let length = u32::from_le_bytes(bytes[36..40].try_into().unwrap()) as usize;
    let end = length.min(bytes.len());
    let digest = Host::digest(&bytes[BODY..end]);
    bytes[4..BODY].copy_from_slice(&digest);
}

#[test]
fn what_is_packed_comes_back_in_order() {
    let bytes = sample();
    assert_eq!(bytes.len() % PAGE, 0);
    let pack = parse(&bytes).unwrap();
    let got: Vec<_> = pack.entries().map(|e| (e.kind, e.name, e.bytes)).collect();
    assert_eq!(got[0], (KIND_FONT, "sans-400", &b"abcde"[..]));
    assert_eq!(got[1], (KIND_FONT, "serif-700", &b"xyz"[..]));
    assert_eq!((got[2].0, got[2].1), (KIND_STRINGS, "strings"));
    assert_eq!(got.len(), 3);
    assert_eq!(pack.font("sans-400"), Some(&b"abcde"[..]));
    assert_eq!(pack.font("sans-700"), None);
    assert_eq!(pack.font("emoji-400"), None);
    assert_eq!(pack.font("sans"), None);
}

#[test]
fn the_header_is_what_was_asked_for() {
    let bytes = sample();
    let h = peek(&bytes).unwrap();
    assert_eq!((h.format, h.count, h.length), (1, 3, bytes.len()));
    assert_eq!(h.tag.as_str(), "pt-BR");
    assert_eq!(h.build.as_str(), "v1.2.3");
    assert_eq!(&bytes[..4], b"INKL");
    assert!(bytes[84..96].iter().all(|&b| b == 0));
}

#[test]
fn the_hash_is_sha256_of_everything_after_it_and_the_id_its_first_16_bytes() {
    let bytes = sample();
    let want = Host::digest(&bytes[36..]);
    let h = peek(&bytes).unwrap();
    assert_eq!(h.hash[..], want[..]);
    assert_eq!(h.id()[..], want[..16]);
    assert_eq!(h.id()[..], bytes[4..20]);
    // The same input makes the same pack; other input another id.
    assert_eq!(bytes, sample());
    let other = pack("en", "", &[], &[]).unwrap();
    assert_ne!(peek(&other).unwrap().id(), h.id());
}

#[test]
fn strings_are_found_by_key() {
    let bytes = sample();
    let strings = parse(&bytes).unwrap().strings().unwrap();
    assert_eq!(strings.len(), 4);
    assert_eq!(strings.get(0), Some("Offline"));
    assert_eq!(strings.get(1), None);
    assert_eq!(strings.get(2), Some("Olá"));
    assert_eq!(strings.get(3), Some(""));
    assert_eq!(strings.get(4), None);
    assert_eq!(strings.get(usize::MAX), None);
    // A pack without strings has none.
    let bytes = pack("en", "", &[], &[]).unwrap();
    let pack = parse(&bytes).unwrap();
    assert!(pack.strings().is_none());
    assert_eq!(pack.entries().count(), 0);
}

#[test]
fn a_longer_partition_is_read_to_the_pack_length() {
    let mut bytes = sample();
    let size = bytes.len();
    bytes.extend_from_slice(&[0xa5; 4096]);
    assert_eq!(parse(&bytes).unwrap().size(), size);
    assert_eq!(peek(&bytes).unwrap().length, size);
    // The signature sector is not covered: any change there leaves the pack valid.
    for at in [size, size + 100, bytes.len() - 1] {
        let mut signed = bytes.clone();
        signed[at] ^= 1;
        assert!(parse(&signed).is_ok());
    }
}

#[test]
fn one_flipped_bit_anywhere_after_the_magic_is_refused() {
    let good = sample();
    for at in 4..good.len() {
        for bit in [0, 3, 7] {
            let mut bad = good.clone();
            bad[at] ^= 1 << bit;
            assert!(parse(&bad).is_err(), "byte {at} bit {bit}");
        }
    }
    for at in 0..4 {
        let mut bad = good.clone();
        bad[at] ^= 1;
        assert_eq!(parse(&bad).unwrap_err(), Error::Magic);
    }
}

#[test]
fn a_cut_off_or_erased_pack_is_refused() {
    assert_eq!(parse(&[0xff; 4096]).unwrap_err(), Error::Magic);
    assert_eq!(parse(&[0; 4096]).unwrap_err(), Error::Magic);
    assert_eq!(parse(&[0xff; 4]).unwrap_err(), Error::Short);
    assert_eq!(parse(&[]).unwrap_err(), Error::Short);
    let good = sample();
    assert_eq!(parse(&good[..good.len() - 1]).unwrap_err(), Error::Short);
    for len in 0..HEADER {
        assert_eq!(parse(&good[..len]).unwrap_err(), Error::Short, "{len}");
        assert_eq!(peek(&good[..len]).unwrap_err(), Error::Short, "{len}");
    }
}

#[test]
fn a_length_that_cannot_be_right_is_refused() {
    let good = sample();
    let with = |length: u32| {
        let mut bad = good.clone();
        bad[36..40].copy_from_slice(&length.to_le_bytes());
        bad
    };
    for length in [0, 1, 4095, good.len() as u32 + 1, 64, (PAGE * 3 + 4) as u32] {
        assert_eq!(peek(&with(length)).unwrap_err(), Error::Length, "{length}");
        assert!(parse(&with(length)).is_err());
    }
    // A length past the partition, however well formed: short, and never read past.
    for length in [good.len() as u32 + PAGE as u32, !4095, 0x8000_0000] {
        assert_eq!(parse(&with(length)).unwrap_err(), Error::Short, "{length}");
    }
    // More entries than the length holds.
    let mut many = good.clone();
    many[42..44].copy_from_slice(&u16::MAX.to_le_bytes());
    assert_eq!(peek(&many).unwrap_err(), Error::Length);
}

#[test]
fn another_format_is_reported_by_peek_and_refused_by_parse_whatever_the_format_1_fields_hold() {
    for format in [2_u16, 0xfffe] {
        let mut bytes = sample();
        let before = peek(&bytes).unwrap();
        bytes[40..42].copy_from_slice(&format.to_le_bytes());
        // A count the length cannot hold, and tag and build that are not text.
        bytes[42..44].copy_from_slice(&u16::MAX.to_le_bytes());
        bytes[44..60].fill(0xff);
        bytes[60..84].fill(0xff);
        let h = peek(&bytes).unwrap();
        assert_eq!(h.format, format);
        assert_eq!(h.length, bytes.len());
        assert_eq!(h.hash, before.hash);
        assert_eq!(&bytes[..4], &MAGIC);
        rehash(&mut bytes);
        assert_eq!(parse(&bytes).unwrap_err(), Error::Format(format));
    }
}

/// A pack with one entry rewritten and the hash made right again.
fn with_entry(at: usize, f: impl FnOnce(&mut [u8])) -> Vec<u8> {
    let mut bytes = sample();
    f(&mut bytes[HEADER + ENTRY * at..HEADER + ENTRY * (at + 1)]);
    rehash(&mut bytes);
    bytes
}

fn set(bytes: &mut [u8], at: usize, v: u32) {
    bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

#[test]
fn a_malformed_entry_is_an_error() {
    let past = with_entry(0, |e| set(e, 4, 4096 - 1));
    assert_eq!(parse(&past).unwrap_err(), Error::Entry(0), "past the pack");
    let long = with_entry(0, |e| set(e, 8, u32::MAX));
    assert_eq!(parse(&long).unwrap_err(), Error::Entry(0), "too long");
    let wrap = with_entry(0, |e| {
        set(e, 4, u32::MAX);
        set(e, 8, 8);
    });
    assert_eq!(
        parse(&wrap).unwrap_err(),
        Error::Entry(0),
        "offset and length wrap"
    );
    // Inside the header or the directory.
    let early = with_entry(0, |e| set(e, 4, 0));
    assert_eq!(
        parse(&early).unwrap_err(),
        Error::Entry(0),
        "offset 0 inside the header"
    );
    let early = with_entry(0, |e| set(e, 4, HEADER as u32));
    assert_eq!(
        parse(&early).unwrap_err(),
        Error::Entry(0),
        "offset inside the directory"
    );
    let name = with_entry(2, |e| e[12..14].copy_from_slice(&[0xff, 0xfe]));
    assert_eq!(parse(&name).unwrap_err(), Error::Entry(2), "name not text");
    // Only padding after the name's first nul.
    let bad = with_entry(0, |e| e[12 + 10] = b'x');
    assert_eq!(
        parse(&bad).unwrap_err(),
        Error::Entry(0),
        "name text after the nul"
    );
    // An unknown kind that is malformed is still refused.
    let bad = with_entry(1, |e| {
        e[..2].copy_from_slice(&99u16.to_le_bytes());
        set(e, 8, u32::MAX);
    });
    assert_eq!(
        parse(&bad).unwrap_err(),
        Error::Entry(1),
        "unknown kind, malformed"
    );
    // The reserved field must be zero, in every entry.
    for i in 0..3 {
        let bad = with_entry(i, |e| e[2] = 1);
        assert_eq!(parse(&bad).unwrap_err(), Error::Entry(i), "reserved {i}");
        let bad = with_entry(i, |e| e[3] = 0x80);
        assert_eq!(parse(&bad).unwrap_err(), Error::Entry(i), "reserved {i}");
    }
    // A font of no bytes.
    let bad = with_entry(0, |e| set(e, 8, 0));
    assert_eq!(
        parse(&bad).unwrap_err(),
        Error::Entry(0),
        "font of no bytes"
    );
}

#[test]
fn unknown_kinds_are_skipped_by_those_who_look_for_a_kind() {
    let bytes = with_entry(1, |e| e[..2].copy_from_slice(&99u16.to_le_bytes()));
    let pack = parse(&bytes).unwrap();
    assert_eq!(pack.entries().count(), 3);
    assert_eq!(pack.font("serif-700"), None);
    assert_eq!(pack.font("sans-400"), Some(&b"abcde"[..]));
    assert!(pack.strings().is_some());
}

/// The strings table changed in place, and the hash made right.
fn with_table(f: impl FnOnce(&mut [u8])) -> Vec<u8> {
    let mut bytes = sample();
    let at = HEADER + ENTRY * 2;
    let offset = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
    let length = u32::from_le_bytes(bytes[at + 8..at + 12].try_into().unwrap()) as usize;
    f(&mut bytes[offset..offset + length]);
    rehash(&mut bytes);
    bytes
}

#[test]
fn a_malformed_strings_table_is_an_error() {
    // More keys than the entry holds slots for.
    for count in [1 << 30, u32::MAX, 5] {
        let bad = with_table(|t| set(t, 0, count));
        assert_eq!(parse(&bad).unwrap_err(), Error::Strings, "{count}");
    }
    // Text outside the table, wrapping, or inside the slots.
    let out = with_table(|t| set(t, 4, 1 << 20));
    assert_eq!(parse(&out).unwrap_err(), Error::Strings);
    let wrap = with_table(|t| {
        set(t, 4, u32::MAX);
        set(t, 8, 8);
    });
    assert_eq!(parse(&wrap).unwrap_err(), Error::Strings);
    let slots = with_table(|t| set(t, 4, 4));
    assert_eq!(parse(&slots).unwrap_err(), Error::Strings);
    // Not UTF-8.
    let utf8 = with_table(|t| {
        let at = u32::from_le_bytes(t[4..8].try_into().unwrap()) as usize;
        t[at] = 0xff;
    });
    assert_eq!(parse(&utf8).unwrap_err(), Error::Strings);
    // A slot of offset zero has no length; (0, 0) is absent, as in `strings_are_found_by_key`.
    let bad = with_table(|t| set(t, 16, 1));
    assert_eq!(parse(&bad).unwrap_err(), Error::Strings);
    // An entry too short for its count, and one with no room for a count.
    for length in [12, 2] {
        let mut short = sample();
        set(&mut short, HEADER + ENTRY * 2 + 8, length);
        rehash(&mut short);
        assert_eq!(parse(&short).unwrap_err(), Error::Strings, "{length}");
    }
}

#[test]
fn the_text_fields_must_be_text() {
    for at in [44usize, 60] {
        let mut bad = sample();
        bad[at] = 0xff;
        rehash(&mut bad);
        assert_eq!(peek(&bad).unwrap_err(), Error::Text);
        assert_eq!(parse(&bad).unwrap_err(), Error::Text);
        // Text after the padding starts.
        let mut bad = sample();
        bad[at + 12] = b'x';
        rehash(&mut bad);
        assert_eq!(parse(&bad).unwrap_err(), Error::Text);
    }
}

#[test]
fn the_builder_refuses_what_does_not_fit() {
    let err = |tag: &str, build: &str, name: &str| {
        let font = Font { name, bytes: b"f" };
        pack(tag, build, &[font], &[]).unwrap_err()
    };
    assert_eq!(
        err(&"x".repeat(17), "", "emoji"),
        BuildError::Text("tag"),
        "tag too long"
    );
    assert_eq!(
        err("en", &"x".repeat(25), "emoji"),
        BuildError::Text("build"),
        "build too long"
    );
    assert_eq!(
        err("e\0n", "", "emoji"),
        BuildError::Text("tag"),
        "nul in tag"
    );
    assert_eq!(
        err("en", "", &"x".repeat(33)),
        BuildError::Text("name"),
        "name too long"
    );
    let empty = Font {
        name: "sans-400",
        bytes: b"",
    };
    assert_eq!(
        pack("en", "", &[empty], &[]).unwrap_err(),
        BuildError::Empty,
        "font of no bytes"
    );
    // A name that fills its field, with no nul, reads back.
    let name = "x".repeat(NAME);
    let font = Font {
        name: &name,
        bytes: b"f",
    };
    let bytes = pack("en", "", &[font], &[]).unwrap();
    assert_eq!(
        parse(&bytes).unwrap().font(&name),
        Some(&b"f"[..]),
        "name fills its field"
    );
    // A tag of 16 bytes fills its field and reads back.
    let tag = "x".repeat(16);
    let bytes = pack(&tag, &"y".repeat(24), &[], &[]).unwrap();
    let h = peek(&bytes).unwrap();
    assert_eq!((h.tag.as_str(), h.build.as_str().len()), (tag.as_str(), 24));
}

#[test]
fn a_big_font_pads_to_pages() {
    let font = vec![7u8; 10_001];
    let entry = Font {
        name: "emoji-500",
        bytes: &font,
    };
    let bytes = pack("en", "", &[entry], &[]).unwrap();
    assert_eq!(bytes.len(), 3 * PAGE);
    assert_eq!(parse(&bytes).unwrap().font("emoji-500"), Some(&font[..]));
}

#[test]
fn reserved_header_bytes_must_be_zero() {
    for at in [84, 90, HEADER - 1] {
        let mut bad = sample();
        bad[at] = 1;
        rehash(&mut bad);
        assert_eq!(parse(&bad).unwrap_err(), Error::Reserved);
    }
}

#[test]
fn a_second_strings_table_is_refused() {
    // A font whose bytes are an empty table, made a second table.
    let font = Font {
        name: "sans-400",
        bytes: &[0; 4],
    };
    let mut bytes = pack("en", "", &[font], &[Some("a")]).unwrap();
    bytes[HEADER..HEADER + 2].copy_from_slice(&KIND_STRINGS.to_le_bytes());
    rehash(&mut bytes);
    assert_eq!(parse(&bytes).unwrap_err(), Error::Strings);
}

#[test]
fn a_duplicate_font_is_refused() {
    let font = |name| Font { name, bytes: b"f" };
    let same = [font("sans-400"), font("serif-400"), font("sans-400")];
    assert_eq!(
        pack("en", "", &same, &[]).unwrap_err(),
        BuildError::Duplicate
    );
    // The same role at another weight, and another role at the same one, are fine.
    let fine = [font("sans-400"), font("sans-700"), font("serif-400")];
    assert!(parse(&pack("en", "", &fine, &[]).unwrap()).is_ok());
    // A pack that has one anyway: entry 1 made a twin of entry 0.
    let mut bytes = pack("en", "", &fine, &[]).unwrap();
    let (a, b) = (HEADER, HEADER + ENTRY);
    let twin = bytes[a + 12..a + 12 + NAME].to_vec();
    bytes[b + 12..b + 12 + NAME].copy_from_slice(&twin);
    rehash(&mut bytes);
    assert_eq!(parse(&bytes).unwrap_err(), Error::Entry(1));
}

#[test]
fn entries_do_not_overlap() {
    // Entry 1 starts inside entry 0.
    let inside = with_entry(1, |e| set(e, 4, HEADER as u32 + 3 * ENTRY as u32));
    assert_eq!(parse(&inside).unwrap_err(), Error::Entry(1));
    // Entry 0 reaches into entry 1.
    let long = with_entry(0, |e| set(e, 8, 9));
    assert_eq!(parse(&long).unwrap_err(), Error::Entry(1));
    // Entries out of pack order.
    let mut swapped = sample();
    let (a, b) = (HEADER + 4, HEADER + ENTRY + 4);
    let first = swapped[a..a + 8].to_vec();
    let second = swapped[b..b + 8].to_vec();
    swapped[a..a + 8].copy_from_slice(&second);
    swapped[b..b + 8].copy_from_slice(&first);
    rehash(&mut swapped);
    assert!(parse(&swapped).is_err());
}

//! The fonts partition's contents: a header, a table of fonts, and the font files.
//!
//! All numbers are little-endian u32 unless stated, and the image is a multiple of 4 bytes:
//!
//! | byte | what |
//! |---|---|
//! | 0 | magic `INKF` |
//! | 4 | hash (u64) of everything from byte 12 to the end |
//! | 12 | total length of the image, in bytes |
//! | 16 | number of fonts |
//! | 20 | the fonts, 44 bytes each: family (32 bytes, NUL-padded), weight, then the offset and length in bytes |
//!
//! Offsets are in bytes from the start of the image and are multiples of 4.

use std::fmt;

pub const MAGIC: [u8; 4] = *b"INKF";
/// The byte where the hash's input starts.
const BODY: usize = 12;
const HEADER: usize = 20;
const ENTRY: usize = 44;
const FAMILY: usize = 32;

/// One font as it goes in an image.
pub struct Font<'a> {
    pub family: &'a str,
    pub weight: u16,
    pub bytes: &'a [u8],
}

/// Why `parse` refused an image.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// Shorter than its header says, or the header is cut off.
    Short,
    /// The first four bytes are not `INKF`: the partition is empty or holds something else.
    Magic,
    /// The content does not hash to what the header holds.
    Hash { found: u64, expected: u64 },
    /// An entry's name is not UTF-8 or its bytes lie outside the image.
    Entry(usize),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Short => write!(f, "shorter than its header"),
            Error::Magic => write!(f, "no fonts image here"),
            Error::Hash { found, expected } => {
                write!(
                    f,
                    "content hashes to {found:016x}, header has {expected:016x}"
                )
            }
            Error::Entry(i) => write!(f, "font {i} is malformed"),
        }
    }
}

impl std::error::Error for Error {}

/// A hash of `bytes`, which must be a multiple of 4 long: one multiply and a fold per word,
/// so a megabyte takes a few milliseconds on the board. For catching an old or damaged image,
/// not an attacker.
pub fn hash(bytes: &[u8]) -> u64 {
    debug_assert!(bytes.len().is_multiple_of(4));
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &word in bytes.as_chunks::<4>().0 {
        let w = u32::from_le_bytes(word);
        h = (h ^ u64::from(w)).wrapping_mul(0x0000_0100_0000_01b3);
        h ^= h >> 29;
    }
    h
}

/// The image holding `fonts`, in that order.
pub fn pack(fonts: &[Font<'_>]) -> Vec<u8> {
    let mut out = vec![0u8; HEADER + ENTRY * fonts.len()];
    out[..4].copy_from_slice(&MAGIC);
    out[16..20].copy_from_slice(&(fonts.len() as u32).to_le_bytes());
    for (i, font) in fonts.iter().enumerate() {
        assert!(font.family.len() < FAMILY, "{}: name too long", font.family);
        let at = HEADER + ENTRY * i;
        out[at..at + font.family.len()].copy_from_slice(font.family.as_bytes());
        let offset = out.len() as u32;
        out[at + 32..at + 36].copy_from_slice(&u32::from(font.weight).to_le_bytes());
        out[at + 36..at + 40].copy_from_slice(&offset.to_le_bytes());
        out[at + 40..at + 44].copy_from_slice(&(font.bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(font.bytes);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    let total = out.len() as u32;
    out[12..16].copy_from_slice(&total.to_le_bytes());
    let h = hash(&out[BODY..]);
    out[4..12].copy_from_slice(&h.to_le_bytes());
    out
}

/// A checked image.
#[derive(Debug)]
pub struct Image<'a> {
    bytes: &'a [u8],
    hash: u64,
    count: usize,
}

/// One font of an image.
#[derive(Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    pub family: &'a str,
    pub weight: u16,
    pub bytes: &'a [u8],
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The image at the start of `bytes` (a partition may be longer), its hash checked against
/// its content, so a damaged or half-written one is refused.
pub fn parse(bytes: &[u8]) -> Result<Image<'_>, Error> {
    if bytes.len() < HEADER {
        return Err(Error::Short);
    }
    if bytes[..4] != MAGIC {
        return Err(Error::Magic);
    }
    let total = word(bytes, 12) as usize;
    let count = word(bytes, 16) as usize;
    let table = count.checked_mul(ENTRY).and_then(|t| t.checked_add(HEADER));
    if !total.is_multiple_of(4) || total > bytes.len() || table.is_none_or(|t| t > total) {
        return Err(Error::Short);
    }
    let bytes = &bytes[..total];
    let expected = u64::from(word(bytes, 4)) | u64::from(word(bytes, 8)) << 32;
    let found = hash(&bytes[BODY..]);
    if found != expected {
        return Err(Error::Hash { found, expected });
    }
    let image = Image {
        bytes,
        hash: found,
        count,
    };
    for i in 0..count {
        image.entry(i)?;
    }
    Ok(image)
}

impl<'a> Image<'a> {
    pub fn hash(&self) -> u64 {
        self.hash
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// The image's own length in bytes.
    pub fn size(&self) -> usize {
        self.bytes.len()
    }

    fn entry(&self, i: usize) -> Result<Entry<'a>, Error> {
        let at = HEADER + ENTRY * i;
        let name = &self.bytes[at..at + FAMILY];
        let name = &name[..name.iter().position(|&b| b == 0).unwrap_or(FAMILY)];
        let family = std::str::from_utf8(name).map_err(|_| Error::Entry(i))?;
        let weight = u16::try_from(word(self.bytes, at + 32)).map_err(|_| Error::Entry(i))?;
        let offset = word(self.bytes, at + 36) as usize;
        let length = word(self.bytes, at + 40) as usize;
        let bytes = offset
            .checked_add(length)
            .and_then(|end| self.bytes.get(offset..end))
            .ok_or(Error::Entry(i))?;
        Ok(Entry {
            family,
            weight,
            bytes,
        })
    }

    pub fn entries(&self) -> impl Iterator<Item = Entry<'a>> + '_ {
        // `parse` checked every entry.
        (0..self.count).map(|i| self.entry(i).expect("checked by parse"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<u8> {
        pack(&[
            Font {
                family: "A",
                weight: 400,
                bytes: b"abcde",
            },
            Font {
                family: "Bb",
                weight: 700,
                bytes: b"",
            },
        ])
    }

    #[test]
    fn what_is_packed_comes_back_in_order() {
        let bytes = sample();
        let image = parse(&bytes).unwrap();
        let got: Vec<_> = image.entries().collect();
        assert_eq!(
            got,
            [
                Entry {
                    family: "A",
                    weight: 400,
                    bytes: b"abcde"
                },
                Entry {
                    family: "Bb",
                    weight: 700,
                    bytes: b""
                }
            ]
        );
        assert_eq!(image.size() % 4, 0);
    }

    #[test]
    fn a_longer_partition_is_read_to_the_image_length() {
        let mut bytes = sample();
        let image_size = bytes.len();
        bytes.extend_from_slice(&[0xff; 100]);
        assert_eq!(parse(&bytes).unwrap().size(), image_size);
    }

    #[test]
    fn an_erased_partition_has_no_image() {
        assert_eq!(parse(&[0xff; 64]).unwrap_err(), Error::Magic);
        assert_eq!(parse(&[0xff; 4]).unwrap_err(), Error::Short);
    }

    #[test]
    fn any_changed_byte_after_the_hash_is_refused() {
        let good = sample();
        for at in 12..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 1;
            assert!(parse(&bad).is_err(), "byte {at}");
        }
    }

    #[test]
    fn a_cut_off_image_is_refused() {
        let good = sample();
        assert_eq!(parse(&good[..good.len() - 4]).unwrap_err(), Error::Short);
    }

    #[test]
    fn the_same_fonts_hash_the_same_and_others_differ() {
        let a = parse(&sample()).unwrap().hash();
        assert_eq!(a, parse(&sample()).unwrap().hash());
        let other = pack(&[Font {
            family: "A",
            weight: 400,
            bytes: b"abcdf",
        }]);
        assert_ne!(a, parse(&other).unwrap().hash());
    }
}

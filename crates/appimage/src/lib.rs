//! What an ESP-IDF app image says of itself, and whether a signed file holds one whole.
//!
//! An image saved by `espflash save-image` with a SHA-256 appended is laid out so:
//!
//! | byte | what |
//! |---|---|
//! | 0 | magic `0xE9` |
//! | 1 | number of segments, 1 to 16 |
//! | 12 | chip id (u16 little-endian): 9 for the ESP32-S3 |
//! | 23 | 1 when a SHA-256 of everything before it is appended |
//! | 24 | the segments: each a load address (u32), a length (u32) and that many bytes |
//! | | zero padding, then one checksum byte, so that the checksum is the last byte of a 16-byte row |
//! | end - 32 | the appended SHA-256 of all the bytes before it |
//!
//! The first segment starts with the 256-byte app descriptor:
//!
//! | byte | what |
//! |---|---|
//! | 32 | descriptor magic `0xABCD5432` (u32 little-endian) |
//! | 48 | version, 32 bytes, NUL-terminated |
//! | 80 | project name, 32 bytes, NUL-terminated |
//! | 176 | SHA-256 of the ELF the image was made from, 32 bytes |
//!
//! The **id** is the first 16 bytes of that ELF hash.
//!
//! A **signed file** is the image, `0xFF` up to the next 4 KiB boundary, and ESP-IDF's 4 KiB
//! signature sector, as `espsecure sign_data --version 2` writes it: up to three 1,216-byte
//! blocks, each a magic `0xE7`, a version `2` (RSA), the SHA-256 of the image with its padding,
//! a public key, a signature and a CRC-32 of all of those, then `0xFF`. This crate checks the
//! sector's structure and that each block names the image in the file. It checks no signature:
//! the device does, when it takes the image.
//!
//! [`peek`] reads only the first [`PEEK`] bytes, so the device can check an image's first
//! chunk. With the `sha256` feature, [`verify`] needs the whole file.

use std::fmt;

/// The bytes `peek` reads.
pub const PEEK: usize = DESC + DESC_LEN;
/// The project name an inkDash image carries.
pub const PROJECT: &str = "inkdash";
/// The ESP32-S3's chip id in an image header.
pub const CHIP_ESP32S3: u16 = 9;
/// The bytes of an [`Info::id`].
pub const ID_LEN: usize = 16;
/// The size of the signature sector, and the alignment the image is padded to before it.
pub const SECTOR: usize = 4096;

const IMAGE_MAGIC: u8 = 0xE9;
const SEGMENTS: usize = 1;
const MAX_SEGMENTS: u8 = 16;
const CHIP: usize = 12;
const HASH_APPENDED: usize = 23;
const HEADER: usize = 24;
const SEGMENT_HEADER: usize = 8;
const DESC: usize = 32;
const DESC_LEN: usize = 256;
const DESC_MAGIC: u32 = 0xABCD_5432;
const VERSION: usize = DESC + 16;
const PROJECT_AT: usize = DESC + 48;
const ELF_SHA: usize = DESC + 144;
const NAME: usize = 32;
const DIGEST: usize = 32;

#[cfg(feature = "sha256")]
const BLOCK: usize = 1216;
#[cfg(feature = "sha256")]
const BLOCKS: usize = 3;
#[cfg(feature = "sha256")]
const BLOCK_MAGIC: u8 = 0xE7;
#[cfg(feature = "sha256")]
const BLOCK_VERSION_RSA: u8 = 2;
/// The bytes the block's CRC covers: everything before it.
#[cfg(feature = "sha256")]
const BLOCK_CRC_AT: usize = 1196;
#[cfg(feature = "sha256")]
const BLOCK_DIGEST: usize = 4;

/// An app's id: the first 16 bytes of its ELF's SHA-256.
pub type Id = [u8; ID_LEN];

/// What the descriptor says, borrowed from the image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info<'a> {
    pub version: &'a str,
    /// The first 16 bytes of the ELF's SHA-256, in the order `shasum -a 256` prints them.
    pub id: Id,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Fewer bytes than the header and descriptor, or than the segments or the digest need.
    Short,
    /// The first byte is not `0xE9`.
    Magic,
    /// The chip id is not the ESP32-S3's.
    Chip(u16),
    /// The header says no SHA-256 is appended.
    NoDigest,
    /// The header's segment count is 0 or more than 16.
    Segments,
    /// The descriptor does not start with its magic.
    Descriptor,
    /// The version or project name is not NUL-terminated within its field, or not UTF-8.
    Text,
    /// The project is not `inkdash`.
    Project,
    /// The appended SHA-256 is not that of the bytes before it.
    Digest,
    /// The file ends at the image or in its padding: there is no signature sector.
    Unsigned,
    /// The bytes between the image and the next 4 KiB boundary are not `0xFF`.
    Padding,
    /// What follows the padding is not exactly one well-formed signature sector.
    Sector,
    /// A signature block names another image than the one in the file.
    SectorDigest,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Short => write!(f, "too short for an app image"),
            Error::Magic => write!(f, "not an app image"),
            Error::Chip(id) => write!(f, "built for chip id {id}, not the ESP32-S3"),
            Error::NoDigest => write!(f, "no SHA-256 appended"),
            Error::Segments => write!(f, "the segment count is not from 1 to {MAX_SEGMENTS}"),
            Error::Descriptor => write!(f, "no app descriptor where it belongs"),
            Error::Text => write!(f, "version or project is not text"),
            Error::Project => write!(f, "not an {PROJECT} image"),
            Error::Digest => write!(f, "appended SHA-256 does not match the image"),
            Error::Unsigned => write!(f, "no signature sector after the image"),
            Error::Padding => write!(f, "the padding before the signature sector is not 0xFF"),
            Error::Sector => write!(f, "the signature sector is not well formed"),
            Error::SectorDigest => write!(f, "a signature block is for another image"),
        }
    }
}

impl std::error::Error for Error {}

/// A NUL-terminated string filling a 32-byte field at `at`; the terminator must be there.
fn field(bytes: &[u8], at: usize) -> Result<&str, Error> {
    let field = &bytes[at..at + NAME];
    let end = field.iter().position(|&b| b == 0).ok_or(Error::Text)?;
    std::str::from_utf8(&field[..end]).map_err(|_| Error::Text)
}

/// What the first [`PEEK`] bytes of `bytes` say, which may be the start of a longer image.
/// Nothing is hashed.
pub fn peek(bytes: &[u8]) -> Result<Info<'_>, Error> {
    if bytes.len() < PEEK {
        return Err(Error::Short);
    }
    if bytes[0] != IMAGE_MAGIC {
        return Err(Error::Magic);
    }
    let chip = u16::from_le_bytes([bytes[CHIP], bytes[CHIP + 1]]);
    if chip != CHIP_ESP32S3 {
        return Err(Error::Chip(chip));
    }
    if bytes[HASH_APPENDED] != 1 {
        return Err(Error::NoDigest);
    }
    if !(1..=MAX_SEGMENTS).contains(&bytes[SEGMENTS]) {
        return Err(Error::Segments);
    }
    let magic = u32::from_le_bytes(bytes[DESC..DESC + 4].try_into().unwrap());
    if magic != DESC_MAGIC {
        return Err(Error::Descriptor);
    }
    if field(bytes, PROJECT_AT)? != PROJECT {
        return Err(Error::Project);
    }
    Ok(Info {
        version: field(bytes, VERSION)?,
        id: bytes[ELF_SHA..ELF_SHA + ID_LEN].try_into().unwrap(),
    })
}

/// Where the image ends in `bytes`, the appended SHA-256 included, found by walking the
/// segment table. Needs every segment header and the bytes up to the digest; the digest
/// itself is not read. The header must say a digest is appended.
pub fn image_end(bytes: &[u8]) -> Result<usize, Error> {
    if bytes.len() < HEADER {
        return Err(Error::Short);
    }
    if bytes[0] != IMAGE_MAGIC {
        return Err(Error::Magic);
    }
    if bytes[HASH_APPENDED] != 1 {
        return Err(Error::NoDigest);
    }
    let count = bytes[SEGMENTS];
    if !(1..=MAX_SEGMENTS).contains(&count) {
        return Err(Error::Segments);
    }
    let mut at = HEADER;
    for _ in 0..count {
        let header = bytes.get(at..at + SEGMENT_HEADER).ok_or(Error::Short)?;
        let length = u32::from_le_bytes(header[4..].try_into().unwrap()) as usize;
        at = (at + SEGMENT_HEADER)
            .checked_add(length)
            .filter(|&end| end <= bytes.len())
            .ok_or(Error::Short)?;
    }
    // A checksum byte, then padding to the end of the 16-byte row.
    let end = (at + 1).next_multiple_of(16) + DIGEST;
    if end > bytes.len() {
        return Err(Error::Short);
    }
    Ok(end)
}

/// Whether `block` is a well-formed RSA signature block, and if so the image digest it names.
#[cfg(feature = "sha256")]
fn block_digest(block: &[u8]) -> Option<&[u8]> {
    let crc = u32::from_le_bytes(block[BLOCK_CRC_AT..BLOCK_CRC_AT + 4].try_into().unwrap());
    let well_formed = block[0] == BLOCK_MAGIC
        && block[1] == BLOCK_VERSION_RSA
        && block[2..4] == [0, 0]
        && crc == crc32fast::hash(&block[..BLOCK_CRC_AT])
        && block[BLOCK_CRC_AT + 4..].iter().all(|&b| b == 0);
    well_formed.then(|| &block[BLOCK_DIGEST..BLOCK_DIGEST + DIGEST])
}

/// [`peek`] of a whole signed file, and a check that it holds one whole image with its
/// signature sector, and nothing else:
///
/// - the image ends where its segments say, and its last 32 bytes are the SHA-256 of the rest;
/// - `0xFF` fills up to the next 4 KiB boundary;
/// - exactly one signature sector follows: a first block that is well formed, then blocks
///   that are well formed or all `0xFF`, then `0xFF`;
/// - each block's digest is the SHA-256 of the image and its padding.
///
/// A file that ends at the image or in its padding is [`Error::Unsigned`]. No signature is
/// checked.
#[cfg(feature = "sha256")]
pub fn verify(bytes: &[u8]) -> Result<Info<'_>, Error> {
    use sha2::{Digest, Sha256};

    let info = peek(bytes)?;
    let end = image_end(bytes)?;
    let (body, digest) = bytes[..end].split_at(end - DIGEST);
    if Sha256::digest(body).as_slice() != digest {
        return Err(Error::Digest);
    }
    let padded = end.next_multiple_of(SECTOR);
    let tail = &bytes[end..];
    let padding_len = (padded - end).min(tail.len());
    if tail[..padding_len].iter().any(|&b| b != 0xFF) {
        return Err(Error::Padding);
    }
    if tail.len() <= padded - end {
        return Err(Error::Unsigned);
    }
    let sector = &bytes[padded..];
    if sector.len() != SECTOR {
        return Err(Error::Sector);
    }
    let image_digest = Sha256::digest(&bytes[..padded]);
    let mut open = true;
    for (n, block) in sector.chunks(BLOCK).take(BLOCKS).enumerate() {
        if block.iter().all(|&b| b == 0xFF) && n > 0 {
            open = false;
            continue;
        }
        // After an empty block only empty blocks may follow.
        let named = block_digest(block).filter(|_| open).ok_or(Error::Sector)?;
        if named != image_digest.as_slice() {
            return Err(Error::SectorDigest);
        }
    }
    if sector[BLOCK * BLOCKS..].iter().any(|&b| b != 0xFF) {
        return Err(Error::Sector);
    }
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ELF: [u8; 32] = [
        0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13,
        14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
    ];

    fn text(at: usize, s: &str, out: &mut [u8]) {
        out[at..at + s.len()].copy_from_slice(s.as_bytes());
    }

    /// An image laid out as espflash writes one: the 24-byte header, a first segment that
    /// starts with the descriptor, `more` further segments of `len` bytes, the checksum row
    /// and the appended digest.
    fn image_with(project: &str, chip: u16, more: &[usize]) -> Vec<u8> {
        let mut out = vec![0u8; HEADER];
        out[0] = IMAGE_MAGIC;
        out[SEGMENTS] = 1 + more.len() as u8;
        out[CHIP..CHIP + 2].copy_from_slice(&chip.to_le_bytes());
        out[HASH_APPENDED] = 1;
        // The first segment: the descriptor and 100 bytes of stand-in code.
        out.extend(0x3c02_0020_u32.to_le_bytes());
        out.extend((DESC_LEN as u32 + 100).to_le_bytes());
        let mut first = vec![0u8; DESC_LEN + 100];
        first[..4].copy_from_slice(&DESC_MAGIC.to_le_bytes());
        text(16, "0.1.0-test", &mut first);
        text(48, project, &mut first);
        first[144..176].copy_from_slice(&ELF);
        out.extend(first);
        for (i, len) in more.iter().enumerate() {
            out.extend((0x4037_0000_u32 + i as u32).to_le_bytes());
            out.extend((*len as u32).to_le_bytes());
            out.extend((0..*len).map(|n| (n * 3 + i) as u8));
        }
        // Zero padding, then the checksum, to the end of a 16-byte row.
        out.resize((out.len() + 1).next_multiple_of(16), 0);
        out[HASH_APPENDED] = 1;
        seal(out)
    }

    fn image(project: &str, chip: u16) -> Vec<u8> {
        image_with(project, chip, &[])
    }

    fn seal(mut out: Vec<u8>) -> Vec<u8> {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(&out);
        out.extend_from_slice(&digest);
        out
    }

    fn good() -> Vec<u8> {
        image(PROJECT, CHIP_ESP32S3)
    }

    /// A signature block for `digest`, as `espsecure sign_data --version 2` lays one out; the
    /// key and the signature are stand-ins.
    fn block(digest: &[u8]) -> Vec<u8> {
        let mut block = vec![0u8; BLOCK];
        block[0] = BLOCK_MAGIC;
        block[1] = BLOCK_VERSION_RSA;
        block[BLOCK_DIGEST..BLOCK_DIGEST + DIGEST].copy_from_slice(digest);
        for (i, b) in block[36..BLOCK_CRC_AT].iter_mut().enumerate() {
            *b = (i * 5) as u8;
        }
        let crc = crc32fast::hash(&block[..BLOCK_CRC_AT]);
        block[BLOCK_CRC_AT..BLOCK_CRC_AT + 4].copy_from_slice(&crc.to_le_bytes());
        block
    }

    /// The file `image` makes once padded and given `blocks` signature blocks.
    fn signed_with(image: &[u8], blocks: usize) -> Vec<u8> {
        use sha2::{Digest, Sha256};
        let mut out = image.to_vec();
        out.resize(image.len().next_multiple_of(SECTOR), 0xFF);
        let digest = Sha256::digest(&out);
        let mut sector = Vec::new();
        for _ in 0..blocks {
            sector.extend(block(&digest));
        }
        sector.resize(SECTOR, 0xFF);
        out.extend(sector);
        out
    }

    fn signed() -> Vec<u8> {
        signed_with(&good(), 1)
    }

    #[test]
    fn a_good_image_says_what_it_is() {
        let bytes = good();
        let info = Info {
            version: "0.1.0-test",
            id: ELF[..16].try_into().unwrap(),
        };
        assert_eq!(peek(&bytes), Ok(info));
        assert_eq!(peek(&bytes[..PEEK]), Ok(info));
        for len in 0..PEEK {
            assert_eq!(peek(&bytes[..len]), Err(Error::Short), "{len}");
        }
        assert_eq!(
            info.id
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            "123456789abcdef0010203040506".to_owned() + "0708"
        );
        assert_eq!(verify(&signed()), Ok(info));
    }

    #[test]
    fn the_end_comes_from_the_segments() {
        // Every length mod 16 of the last segment, so the segments end on each column of a row
        // and the padding before the checksum runs from none to 15 bytes.
        let rows: Vec<[usize; 1]> = (0..16).map(|n| [n]).collect();
        let cases = [&[][..], &[7], &[0, 33], &[4096, 1, 15, 16, 17]]
            .into_iter()
            .chain(rows.iter().map(|n| &n[..]));
        for more in cases {
            let bytes = image_with(PROJECT, CHIP_ESP32S3, more);
            assert_eq!(image_end(&bytes), Ok(bytes.len()), "{more:?}");
            // With a signature sector after it, or any other bytes, the end is the same.
            let mut longer = signed_with(&bytes, 1);
            assert_eq!(image_end(&longer), Ok(bytes.len()), "{more:?}");
            longer.extend([1, 2, 3]);
            assert_eq!(image_end(&longer), Ok(bytes.len()));
            // Whole rows: the end is a digest after a multiple of 16.
            assert_eq!((bytes.len() - DIGEST) % 16, 0);
        }
    }

    #[test]
    fn an_image_cut_before_its_end_has_none() {
        let bytes = image_with(PROJECT, CHIP_ESP32S3, &[20, 20]);
        for len in 0..bytes.len() {
            assert_eq!(image_end(&bytes[..len]), Err(Error::Short), "{len}");
        }
    }

    #[test]
    fn a_header_that_is_not_ours_is_refused_for_its_reason() {
        // `image_end` reads the same header fields and refuses them alike.
        let mut bytes = good();
        bytes[0] = 0;
        assert_eq!(peek(&bytes), Err(Error::Magic));
        assert_eq!(image_end(&bytes), Err(Error::Magic));

        assert_eq!(peek(&image(PROJECT, 5)), Err(Error::Chip(5)));

        let mut bytes = good();
        bytes[HASH_APPENDED] = 0;
        assert_eq!(peek(&bytes), Err(Error::NoDigest));
        assert_eq!(image_end(&bytes), Err(Error::NoDigest));

        for count in [0, 17, 255] {
            let mut bytes = good();
            bytes[SEGMENTS] = count;
            assert_eq!(image_end(&bytes), Err(Error::Segments));
            assert_eq!(peek(&bytes), Err(Error::Segments));
        }
        // A segment that claims more than the file has, or more than a u32 and an offset hold.
        let mut bytes = good();
        bytes[HEADER + 4..HEADER + 8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(image_end(&bytes), Err(Error::Short));

        let mut bytes = good();
        bytes[DESC] ^= 1;
        assert_eq!(peek(&bytes), Err(Error::Descriptor));

        assert_eq!(peek(&image("other", CHIP_ESP32S3)), Err(Error::Project));
        assert_eq!(peek(&image("inkdash2", CHIP_ESP32S3)), Err(Error::Project));
        assert_eq!(peek(&image("inkdas", CHIP_ESP32S3)), Err(Error::Project));

        // `verify` checks the header before the digest: the image digest is wrong here too, so
        // the header's reason comes out only if the header is checked first.
        let sign = |mut image: Vec<u8>| {
            image[HEADER + SEGMENT_HEADER + DESC_LEN + 50] ^= 1;
            signed_with(&image, 1)
        };
        assert_eq!(
            verify(&sign(image("other", CHIP_ESP32S3))),
            Err(Error::Project)
        );
        assert_eq!(verify(&sign(image(PROJECT, 2))), Err(Error::Chip(2)));
    }

    #[test]
    fn text_that_is_unterminated_or_not_utf8_is_refused() {
        let mut bytes = good();
        bytes[PROJECT_AT..PROJECT_AT + NAME].fill(b'a');
        assert_eq!(peek(&bytes), Err(Error::Text));

        let mut bytes = good();
        bytes[VERSION..VERSION + NAME].fill(b'1');
        assert_eq!(peek(&bytes), Err(Error::Text));

        let mut bytes = good();
        bytes[VERSION] = 0xff;
        assert_eq!(peek(&bytes), Err(Error::Text));
    }

    #[test]
    fn a_signed_file_is_whole_with_one_to_three_blocks_or_no_padding() {
        for blocks in 1..=BLOCKS {
            let bytes = signed_with(&good(), blocks);
            assert!(verify(&bytes).is_ok(), "{blocks} blocks");
        }
        // Up to 16 segments, the most there may be.
        for more in [&[][..], &[5], &[1000, 3], &[1; 15]] {
            let bytes = signed_with(&image_with(PROJECT, CHIP_ESP32S3, more), 1);
            assert!(verify(&bytes).is_ok(), "{more:?}");
        }
        // An image that fills its block exactly has no padding.
        // Grow the first segment's neighbour until the image ends on a 4 KiB boundary.
        let base = image_with(PROJECT, CHIP_ESP32S3, &[0]).len();
        let more = SECTOR - base % SECTOR;
        // The extra segment has an 8-byte header and rows of 16 after the checksum row.
        let bytes = (more..more + 64)
            .map(|n| image_with(PROJECT, CHIP_ESP32S3, &[n]))
            .find(|b| b.len() % SECTOR == 0)
            .expect("some length lands on the boundary");
        let file = signed_with(&bytes, 1);
        assert_eq!(file.len(), bytes.len() + SECTOR);
        assert!(verify(&file).is_ok());
    }

    #[test]
    fn a_file_without_a_sector_is_unsigned() {
        let bytes = good();
        assert_eq!(verify(&bytes), Err(Error::Unsigned));
        // Padded as a signature would need, but no sector.
        let mut padded = bytes.clone();
        padded.resize(bytes.len().next_multiple_of(SECTOR), 0xFF);
        assert_eq!(verify(&padded), Err(Error::Unsigned));
        // Part of the padding.
        padded.truncate(bytes.len() + 3);
        assert_eq!(verify(&padded), Err(Error::Unsigned));
    }

    #[test]
    fn a_sector_that_is_cut_or_extended_is_refused() {
        let bytes = signed();
        let start = bytes.len() - SECTOR;
        for len in start + 1..bytes.len() {
            assert_eq!(verify(&bytes[..len]), Err(Error::Sector), "{len}");
        }
        let mut longer = bytes.clone();
        longer.push(0xFF);
        assert_eq!(verify(&longer), Err(Error::Sector));
        let mut more = bytes.clone();
        more.extend(&bytes[start..]);
        assert_eq!(verify(&more), Err(Error::Sector));
    }

    #[test]
    fn a_sector_that_is_not_well_formed_is_refused() {
        let file = signed();
        let sector = file.len() - SECTOR;
        let at = |n: usize| sector + n * BLOCK;
        // The first block missing, or with a wrong magic, version, reserved byte or CRC.
        let mut bad = file.clone();
        bad[sector..].fill(0xFF);
        assert_eq!(verify(&bad), Err(Error::Sector));
        for i in [
            0,
            1,
            2,
            3,
            BLOCK_CRC_AT,
            BLOCK_CRC_AT + 3,
            BLOCK - 1,
            100,
            500,
        ] {
            let mut bad = file.clone();
            bad[sector + i] ^= 1;
            assert!(matches!(verify(&bad), Err(Error::Sector)), "byte {i}");
        }
        // A second block that is neither a block nor empty, or after an empty one.
        let mut bad = file.clone();
        bad[at(1)] = 0;
        assert_eq!(verify(&bad), Err(Error::Sector));
        let mut bad = signed_with(&good(), 3);
        bad[at(1)..at(2)].fill(0xFF);
        assert_eq!(verify(&bad), Err(Error::Sector));
        // Bytes in the tail after the third block.
        let mut bad = file.clone();
        bad[at(3)] = 0;
        assert_eq!(verify(&bad), Err(Error::Sector));
    }

    #[test]
    fn a_block_for_another_image_is_refused() {
        let other = signed_with(&image_with(PROJECT, CHIP_ESP32S3, &[1]), 1);
        let mut file = signed();
        let sector = file.len() - SECTOR;
        file[sector..sector + BLOCK].copy_from_slice(&other[other.len() - SECTOR..][..BLOCK]);
        assert_eq!(verify(&file), Err(Error::SectorDigest));
        // A second block is held to the same digest.
        let mut file = signed_with(&good(), 2);
        let sector = file.len() - SECTOR;
        file[sector + BLOCK..sector + 2 * BLOCK]
            .copy_from_slice(&other[other.len() - SECTOR..][..BLOCK]);
        assert_eq!(verify(&file), Err(Error::SectorDigest));
    }

    #[test]
    fn padding_that_is_not_ff_is_refused() {
        let file = signed();
        let end = good().len();
        for i in [end, end + 1, SECTOR - 1] {
            let mut bad = file.clone();
            bad[i] = 0;
            assert_eq!(verify(&bad), Err(Error::Padding), "byte {i}");
        }
    }

    #[test]
    fn a_flipped_byte_anywhere_in_a_signed_file_is_caught() {
        let file = signed();
        for i in 0..file.len() {
            let mut bad = file.clone();
            bad[i] ^= 1;
            assert!(verify(&bad).is_err(), "byte {i}");
        }
        // A byte of the image's code, or of its own digest, is the image digest's to catch.
        let end = good().len();
        for i in [end - DIGEST - 20, end - 1] {
            let mut bad = file.clone();
            bad[i] ^= 1;
            assert_eq!(verify(&bad), Err(Error::Digest), "byte {i}");
        }
    }

    #[test]
    fn a_signed_file_cut_at_any_length_is_not_good() {
        let file = signed();
        for len in 0..file.len() {
            assert!(verify(&file[..len]).is_err(), "{len} bytes");
        }
    }

    /// The block `espsecure sign_data --version 2` wrote for an image of 432 bytes (RSA-3072,
    /// a throwaway key): its first 1,196 bytes and the CRC-32 ESP-IDF's ROM computes over them.
    #[test]
    fn the_crc_is_the_one_espsecure_writes() {
        let vector = include_bytes!("../tests/espsecure-block.bin");
        assert_eq!(vector.len(), BLOCK);
        let crc = u32::from_le_bytes(vector[BLOCK_CRC_AT..BLOCK_CRC_AT + 4].try_into().unwrap());
        assert_eq!(crc32fast::hash(&vector[..BLOCK_CRC_AT]), crc);
        assert!(block_digest(vector).is_some());
    }
}

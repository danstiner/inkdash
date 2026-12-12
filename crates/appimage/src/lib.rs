//! What an ESP-IDF app image says of itself, from its first bytes.
//!
//! An image saved by `espflash save-image` with a SHA-256 appended is laid out so:
//!
//! | byte | what |
//! |---|---|
//! | 0 | magic `0xE9` |
//! | 12 | chip id (u16 little-endian): 9 for the ESP32-S3 |
//! | 23 | 1 when a SHA-256 of everything before it is appended |
//! | 32 | the app descriptor, 256 bytes, its first segment's data: |
//! | 32 | descriptor magic `0xABCD5432` (u32 little-endian) |
//! | 48 | version, 32 bytes, NUL-terminated |
//! | 80 | project name, 32 bytes, NUL-terminated |
//! | 176 | SHA-256 of the ELF the image was made from, 32 bytes |
//! | end - 32 | the appended SHA-256 of all the bytes before it |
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

const IMAGE_MAGIC: u8 = 0xE9;
const CHIP: usize = 12;
const HASH_APPENDED: usize = 23;
const DESC: usize = 32;
const DESC_LEN: usize = 256;
const DESC_MAGIC: u32 = 0xABCD_5432;
const VERSION: usize = DESC + 16;
const PROJECT_AT: usize = DESC + 48;
const ELF_SHA: usize = DESC + 144;
const NAME: usize = 32;
#[cfg(feature = "sha256")]
const DIGEST: usize = 32;

/// What the descriptor says, borrowed from the image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info<'a> {
    pub version: &'a str,
    /// The first 8 bytes of the ELF's SHA-256, read as a big-endian number so that
    /// `{:016x}` prints the start of what `shasum -a 256` prints for the ELF.
    pub id: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Fewer bytes than the header and descriptor, or (for `verify`) than those and a digest.
    Short,
    /// The first byte is not `0xE9`.
    Magic,
    /// The chip id is not the ESP32-S3's.
    Chip(u16),
    /// The header says no SHA-256 is appended.
    NoDigest,
    /// The descriptor does not start with its magic.
    Descriptor,
    /// The version or project name is not NUL-terminated within its field, or not UTF-8.
    Text,
    /// The project is not `inkdash`.
    Project,
    /// The appended SHA-256 is not that of the bytes before it.
    Digest,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Short => write!(f, "too short for an app image"),
            Error::Magic => write!(f, "not an app image"),
            Error::Chip(id) => write!(f, "built for chip id {id}, not the ESP32-S3"),
            Error::NoDigest => write!(f, "no SHA-256 appended"),
            Error::Descriptor => write!(f, "no app descriptor where it belongs"),
            Error::Text => write!(f, "version or project is not text"),
            Error::Project => write!(f, "not an {PROJECT} image"),
            Error::Digest => write!(f, "appended SHA-256 does not match the image"),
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
    let magic = u32::from_le_bytes(bytes[DESC..DESC + 4].try_into().unwrap());
    if magic != DESC_MAGIC {
        return Err(Error::Descriptor);
    }
    if field(bytes, PROJECT_AT)? != PROJECT {
        return Err(Error::Project);
    }
    let id = u64::from_be_bytes(bytes[ELF_SHA..ELF_SHA + 8].try_into().unwrap());
    Ok(Info {
        version: field(bytes, VERSION)?,
        id,
    })
}

/// [`peek`] of a whole image, and a check that its last 32 bytes are the SHA-256 of the
/// rest.
#[cfg(feature = "sha256")]
pub fn verify(bytes: &[u8]) -> Result<Info<'_>, Error> {
    use sha2::{Digest, Sha256};

    if bytes.len() < PEEK + DIGEST {
        return Err(Error::Short);
    }
    let info = peek(bytes)?;
    let (body, digest) = bytes.split_at(bytes.len() - DIGEST);
    if Sha256::digest(body).as_slice() != digest {
        return Err(Error::Digest);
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

    /// An image laid out as espflash writes one, with a stand-in for the code: the 24-byte
    /// header, a segment header, the descriptor, some bytes, and the appended digest.
    fn image(project: &str, chip: u16) -> Vec<u8> {
        let mut out = vec![0u8; PEEK + 100];
        out[0] = IMAGE_MAGIC;
        out[1] = 1;
        out[CHIP..CHIP + 2].copy_from_slice(&chip.to_le_bytes());
        out[HASH_APPENDED] = 1;
        out[24..28].copy_from_slice(&0x3c02_0020u32.to_le_bytes());
        out[28..32].copy_from_slice(&(DESC_LEN as u32 + 100).to_le_bytes());
        out[DESC..DESC + 4].copy_from_slice(&DESC_MAGIC.to_le_bytes());
        text(VERSION, "0.1.0-test", &mut out);
        text(PROJECT_AT, project, &mut out);
        out[ELF_SHA..ELF_SHA + 32].copy_from_slice(&ELF);
        for (i, b) in out[PEEK..].iter_mut().enumerate() {
            *b = i as u8;
        }
        seal(out)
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

    #[test]
    fn a_good_image_says_what_it_is() {
        let bytes = good();
        let info = Info {
            version: "0.1.0-test",
            id: 0x1234_5678_9abc_def0,
        };
        assert_eq!(peek(&bytes), Ok(info));
        assert_eq!(peek(&bytes[..PEEK]), Ok(info));
        assert_eq!(format!("{:016x}", info.id), "123456789abcdef0");
        #[cfg(feature = "sha256")]
        assert_eq!(verify(&bytes), Ok(info));
    }

    #[test]
    fn a_cut_header_is_short() {
        let bytes = good();
        for len in 0..PEEK {
            assert_eq!(peek(&bytes[..len]), Err(Error::Short), "{len}");
        }
    }

    #[test]
    fn a_header_that_is_not_ours_is_refused_for_its_reason() {
        let mut bytes = good();
        bytes[0] = 0;
        assert_eq!(peek(&bytes), Err(Error::Magic));

        assert_eq!(peek(&image(PROJECT, 5)), Err(Error::Chip(5)));

        let mut bytes = good();
        bytes[HASH_APPENDED] = 0;
        assert_eq!(peek(&bytes), Err(Error::NoDigest));

        let mut bytes = good();
        bytes[DESC] ^= 1;
        assert_eq!(peek(&bytes), Err(Error::Descriptor));

        assert_eq!(peek(&image("other", CHIP_ESP32S3)), Err(Error::Project));
        assert_eq!(peek(&image("inkdash2", CHIP_ESP32S3)), Err(Error::Project));
        assert_eq!(peek(&image("inkdas", CHIP_ESP32S3)), Err(Error::Project));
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

    #[cfg(feature = "sha256")]
    #[test]
    fn verify_refuses_what_the_digest_does_not_cover_or_match() {
        let bytes = good();
        // Every byte flipped in turn, in the digest and out of it, is caught: by the digest
        // or, in the header, by the field's own check.
        for i in 0..bytes.len() {
            let mut bad = bytes.clone();
            bad[i] ^= 1;
            assert!(verify(&bad).is_err(), "byte {i}");
        }
        let mut bad = bytes.clone();
        bad[PEEK + 10] ^= 1;
        assert_eq!(verify(&bad), Err(Error::Digest));
        // Cut short, at any length: never read as a good image.
        for len in 0..bytes.len() {
            assert!(verify(&bytes[..len]).is_err(), "{len} bytes");
        }
        assert_eq!(verify(&bytes[..PEEK + DIGEST - 1]), Err(Error::Short));
        // Padding after the digest means the digest is not the last 32 bytes.
        let mut padded = bytes.clone();
        padded.push(0);
        assert_eq!(verify(&padded), Err(Error::Digest));
    }

    #[cfg(feature = "sha256")]
    #[test]
    fn verify_checks_the_header_before_the_digest() {
        assert_eq!(verify(&image("other", CHIP_ESP32S3)), Err(Error::Project));
        assert_eq!(verify(&image(PROJECT, 2)), Err(Error::Chip(2)));
    }
}

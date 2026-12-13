//! The locale pack: what the `locale` partition holds, fonts and the device's strings.
//!
//! Little-endian. A pack is a multiple of [`PAGE`] bytes long, zero-padded:
//!
//! | byte | what |
//! |---|---|
//! | 0 | magic `INKL` |
//! | 4 | hash, 32 bytes: the SHA-256 of everything from byte 36 to the pack's end |
//! | 36 | length of the pack in bytes (u32), padding included |
//! | 40 | format (u16), [`FORMAT`] |
//! | 42 | number of entries (u16) |
//! | 44 | tag, 16 bytes, NUL-padded BCP-47 (`en`, `pt-BR`) |
//! | 60 | build, 24 bytes, NUL-padded: the version of the tree that made it, for logs |
//! | 84 | reserved, zero |
//! | 96 | entries, 44 bytes each: kind (u16), weight (u16), offset (u32), length (u32), name (32 bytes) |
//!
//! The leading fields (magic, hash, length, format) are frozen across every format, so
//! [`peek`] can report a pack of a format it does not read. The rest of the header is format 1's.
//!
//! Offsets are in bytes from the start of the pack. Entries are in pack order: each starts at or
//! after the end of the one before it (the first after the directory), so none overlap. A font
//! entry's name is its role: `sans`,
//! `serif` or `emoji`, what the styles ask for rather than a typeface (the pack does not check
//! them; the program that reads it knows which it needs). Its weight is the slot the text styles
//! ask for (400, 500, 700), not necessarily the font's own weight, and its bytes are a font
//! file, never empty. No two fonts share a role and weight. A strings entry (at most one) is a table, see [`Strings`]. Every entry must be well
//! formed, whatever its kind; entries of a kind this crate does not know are then skipped. The
//! pack's [`id`](Header::id) is the first 16 bytes of its hash. Bytes after the pack's length
//! (the signature sector) are not covered.
//!
//! Reading allocates nothing. [`pack`] makes packs, for the tools and the tests.

use std::fmt;

mod build;
pub use build::{BuildError, Font, pack};

use sha2::{Digest, Sha256};

pub const MAGIC: [u8; 4] = *b"INKL";
/// The format this crate reads and writes.
pub const FORMAT: u16 = 1;
/// A pack's length is a multiple of this, the flash's sector size.
pub const PAGE: usize = 4096;
/// The bytes [`peek`] reads.
pub const HEADER: usize = 96;
/// Bytes per directory entry.
pub const ENTRY: usize = 44;
/// The byte where the hash's input starts.
pub const BODY: usize = 36;

pub const TAG: usize = 16;
pub const BUILD: usize = 24;
pub const NAME: usize = 32;

/// Entry kind: a font file, named by its role.
pub const KIND_FONT: u16 = 1;
/// Entry kind: the strings table.
pub const KIND_STRINGS: u16 = 2;

/// Why a pack was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Shorter than its header, or than its own length says.
    Short,
    /// The first four bytes are not `INKL`: the partition is empty or holds something else.
    Magic,
    /// The length is not a multiple of [`PAGE`], or (format 1) too small for the directory.
    Length,
    /// A format this crate does not read.
    Format(u16),
    /// The content does not hash to what the header holds.
    Hash,
    /// The tag or the build is not text (format 1).
    Text,
    /// Entry `i` is malformed: its name, its bytes outside the pack, inside the header or the
    /// entries before it, a font with no bytes or a second of a role and weight.
    Entry(usize),
    /// The strings table is malformed, or there is more than one.
    Strings,
    /// The reserved header bytes are not zero.
    Reserved,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Short => write!(f, "shorter than its header says"),
            Error::Magic => write!(f, "no locale pack here"),
            Error::Length => write!(f, "bad length"),
            Error::Format(n) => write!(f, "format {n} is not one this app reads"),
            Error::Hash => write!(f, "content does not match its hash"),
            Error::Text => write!(f, "tag or build is not text"),
            Error::Entry(i) => write!(f, "entry {i} is malformed"),
            Error::Strings => write!(f, "strings table is malformed or repeated"),
            Error::Reserved => write!(f, "reserved header bytes are not zero"),
        }
    }
}

impl std::error::Error for Error {}

/// A NUL-padded text field.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Text<const N: usize>(pub [u8; N]);

impl<const N: usize> Text<N> {
    /// The text before the first NUL; empty if it is not UTF-8 (`peek` and `parse` check).
    pub fn as_str(&self) -> &str {
        let end = self.0.iter().position(|&b| b == 0).unwrap_or(N);
        std::str::from_utf8(&self.0[..end]).unwrap_or("")
    }

    fn checked(bytes: &[u8]) -> Result<Self, Error> {
        let mut out = [0; N];
        out.copy_from_slice(&bytes[..N]);
        let end = out.iter().position(|&b| b == 0).unwrap_or(N);
        std::str::from_utf8(&out[..end]).map_err(|_| Error::Text)?;
        // Nothing but padding after the first NUL.
        if out[end..].iter().any(|&b| b != 0) {
            return Err(Error::Text);
        }
        Ok(Text(out))
    }
}

impl<const N: usize> fmt::Debug for Text<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.as_str())
    }
}

/// What a pack's header says, read without the rest of the pack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// The hash the pack claims; `peek` cannot check it.
    pub hash: [u8; 32],
    /// The pack's length in bytes, a multiple of [`PAGE`].
    pub length: usize,
    pub format: u16,
    /// The fields below are format 1's: zero and empty for a pack of another format.
    pub count: usize,
    pub tag: Text<TAG>,
    pub build: Text<BUILD>,
}

impl Header {
    /// The pack's identity: the first 16 bytes of its hash.
    pub fn id(&self) -> [u8; 16] {
        let mut id = [0; 16];
        id.copy_from_slice(&self.hash[..16]);
        id
    }
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize
}

/// The header at the start of `bytes`, which need hold only its first [`HEADER`] bytes. Only the
/// frozen fields are checked for every pack: the magic and a length that is a whole number of
/// pages (the hash is for [`parse`]). A pack of format 1 also has its entry count, tag and build
/// checked; another format is reported as it is, with the format-1 fields empty.
pub fn peek(bytes: &[u8]) -> Result<Header, Error> {
    if bytes.len() < HEADER {
        return Err(Error::Short);
    }
    if bytes[..4] != MAGIC {
        return Err(Error::Magic);
    }
    let length = u32_at(bytes, 36);
    if length == 0 || !length.is_multiple_of(PAGE) {
        return Err(Error::Length);
    }
    let mut hash = [0; 32];
    hash.copy_from_slice(&bytes[4..36]);
    let format = u16_at(bytes, 40);
    let mut header = Header {
        hash,
        length,
        format,
        count: 0,
        tag: Text([0; TAG]),
        build: Text([0; BUILD]),
    };
    if format == FORMAT {
        header.count = usize::from(u16_at(bytes, 42));
        if header.count * ENTRY + HEADER > length {
            return Err(Error::Length);
        }
        header.tag = Text::checked(&bytes[44..44 + TAG])?;
        header.build = Text::checked(&bytes[60..60 + BUILD])?;
    }
    Ok(header)
}

/// A checked pack.
#[derive(Clone, Copy)]
pub struct Pack<'a> {
    bytes: &'a [u8],
    header: Header,
}

impl fmt::Debug for Pack<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Pack").field(&self.header).finish()
    }
}

/// One entry of a pack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    pub kind: u16,
    /// The slot the text styles ask for (400, 500, 700); not necessarily the font's own weight.
    pub weight: u16,
    pub name: &'a str,
    pub bytes: &'a [u8],
}

/// The pack at the start of `bytes` (a partition may be longer), hashed against its header, so a
/// damaged or half-written one is refused. Reads nothing past the pack's length.
pub fn parse(bytes: &[u8]) -> Result<Pack<'_>, Error> {
    let header = peek(bytes)?;
    if header.length > bytes.len() {
        return Err(Error::Short);
    }
    let bytes = &bytes[..header.length];
    if Sha256::digest(&bytes[BODY..])[..] != header.hash {
        return Err(Error::Hash);
    }
    if header.format != FORMAT {
        return Err(Error::Format(header.format));
    }
    if bytes[84..HEADER].iter().any(|&b| b != 0) {
        return Err(Error::Reserved);
    }
    let pack = Pack { bytes, header };
    let mut tables = 0;
    let mut taken = HEADER + ENTRY * header.count;
    for i in 0..header.count {
        let (offset, end) = pack.range(i)?;
        if offset < taken {
            return Err(Error::Entry(i));
        }
        taken = end;
        let entry = pack.entry(i)?;
        match entry.kind {
            KIND_FONT => {
                if entry.bytes.is_empty() {
                    return Err(Error::Entry(i));
                }
                for j in 0..i {
                    let other = pack.entry(j)?;
                    if (other.kind, other.weight, other.name)
                        == (KIND_FONT, entry.weight, entry.name)
                    {
                        return Err(Error::Entry(i));
                    }
                }
            }
            KIND_STRINGS => {
                Strings::new(entry.bytes)?;
                tables += 1;
            }
            _ => {}
        }
    }
    if tables > 1 {
        return Err(Error::Strings);
    }
    Ok(pack)
}

impl<'a> Pack<'a> {
    pub fn header(&self) -> &Header {
        &self.header
    }

    /// The pack's own length in bytes.
    pub fn size(&self) -> usize {
        self.bytes.len()
    }

    /// Where entry `i`'s bytes start and end, inside the pack and past the directory.
    fn range(&self, i: usize) -> Result<(usize, usize), Error> {
        let at = HEADER + ENTRY * i;
        let offset = u32_at(self.bytes, at + 4);
        let length = u32_at(self.bytes, at + 8);
        offset
            .checked_add(length)
            .filter(|&end| offset >= HEADER + ENTRY * self.header.count && end <= self.bytes.len())
            .map(|end| (offset, end))
            .ok_or(Error::Entry(i))
    }

    fn entry(&self, i: usize) -> Result<Entry<'a>, Error> {
        let at = HEADER + ENTRY * i;
        let name = &self.bytes[at + 12..at + 12 + NAME];
        // Checked like the header's text: UTF-8, and nothing but NULs after the first.
        Text::<NAME>::checked(name).map_err(|_| Error::Entry(i))?;
        let end = name.iter().position(|&b| b == 0).unwrap_or(NAME);
        let name = std::str::from_utf8(&name[..end]).map_err(|_| Error::Entry(i))?;
        let (offset, end) = self.range(i)?;
        Ok(Entry {
            kind: u16_at(self.bytes, at),
            weight: u16_at(self.bytes, at + 2),
            name,
            bytes: &self.bytes[offset..end],
        })
    }

    /// The entries in directory order, unknown kinds included for the caller to skip.
    pub fn entries(&self) -> impl Iterator<Item = Entry<'a>> + '_ {
        // `parse` checked every entry.
        (0..self.header.count).filter_map(|i| self.entry(i).ok())
    }

    /// The font for `role` at `weight`.
    pub fn font(&self, role: &str, weight: u16) -> Option<&'a [u8]> {
        self.entries()
            .find(|e| e.kind == KIND_FONT && e.name == role && e.weight == weight)
            .map(|e| e.bytes)
    }

    /// The strings table, if the pack has one.
    pub fn strings(&self) -> Option<Strings<'a>> {
        let entry = self.entries().find(|e| e.kind == KIND_STRINGS)?;
        Strings::new(entry.bytes).ok()
    }
}

/// The strings table: a count (u32), then per key an offset and a length (u32 each, offsets
/// from the table's start; (0, 0) means the pack has no text for that key, and offset 0 with a
/// length is malformed), then UTF-8 text. The
/// key is the index.
#[derive(Clone, Copy)]
pub struct Strings<'a> {
    bytes: &'a [u8],
}

impl fmt::Debug for Strings<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Strings({} keys)", self.len())
    }
}

impl<'a> Strings<'a> {
    fn new(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < 4 {
            return Err(Error::Strings);
        }
        let table = Strings { bytes };
        let count = table.len();
        let head = count
            .checked_mul(8)
            .and_then(|n| n.checked_add(4))
            .ok_or(Error::Strings)?;
        if head > bytes.len() {
            return Err(Error::Strings);
        }
        for key in 0..count {
            table.slot(key).ok_or(Error::Strings)?;
        }
        Ok(table)
    }

    /// The number of keys the table has a slot for.
    pub fn len(&self) -> usize {
        u32_at(self.bytes, 0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The text of `key`, or `None` for a key the pack lacks: past the table, (0, 0), or
    /// not UTF-8. The caller shows its built-in English.
    pub fn get(&self, key: usize) -> Option<&'a str> {
        self.slot(key).flatten()
    }

    /// `Some(None)` for an absent key, `None` for a malformed slot.
    fn slot(&self, key: usize) -> Option<Option<&'a str>> {
        if key >= self.len() {
            return Some(None);
        }
        let at = 4 + 8 * key;
        let offset = u32_at(self.bytes, at);
        let length = u32_at(self.bytes, at + 4);
        if offset == 0 {
            return (length == 0).then_some(None);
        }
        let end = offset.checked_add(length)?;
        let text = self
            .bytes
            .get(offset..end)
            .filter(|_| offset >= 4 + 8 * self.len())?;
        std::str::from_utf8(text).ok().map(Some)
    }
}

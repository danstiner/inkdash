//! Slots in flash for what the add-on sends, so a cookbook, a recipe or a photo opens with the
//! link down.
//!
//! The region holds fixed slots: 2 of 64 KiB for cookbooks, 32 of 32 KiB for recipes and 32 of
//! 68 KiB for photos, 3.25 MB in all. A slot is a [`HEADER`]-byte header (format, kind, key,
//! `hash`, length, a write count and two checksums) followed by the message's bytes as they
//! arrived.
//!
//! A write goes a sector per [`Cache::step`]: each step erases one sector and writes its part
//! of the body, and the last step writes the header. The first erase takes the old header
//! with it, so a power cut at any point leaves the slot empty or whole. A slot whose header
//! fails its checksum reads as empty, and so does one of another format. The body's checksum
//! is checked when it is read, and a slot that fails is dropped.
//!
//! A write takes the slot of the same key, else an empty slot, else the oldest written. The
//! index is a fixed array built by [`Cache::open`].

#![no_std]
#![forbid(unsafe_code)]

mod crc;
mod header;

use header::{Header, decode, encode};

/// The flash's erase sector.
pub const SECTOR: usize = 4096;

/// The bytes of a slot's header; the body follows.
pub const HEADER: usize = header::LEN;

/// The layout version. A slot of another one reads as empty.
pub const FORMAT: u16 = 1;

/// The bytes of the region the slots use.
pub const USED: usize = 3328 * 1024;

const SLOTS: usize = 66;

/// What a slot holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Cookbook = 1,
    Recipe = 2,
    Photo = 3,
}

impl Kind {
    const ALL: [Kind; 3] = [Kind::Cookbook, Kind::Recipe, Kind::Photo];

    fn from_u8(n: u8) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| *k as u8 == n)
    }

    /// How many slots there are of this kind.
    pub const fn slots(self) -> usize {
        match self {
            Kind::Cookbook => 2,
            Kind::Recipe | Kind::Photo => 32,
        }
    }

    /// The bytes of one slot of this kind, header included.
    pub const fn size(self) -> usize {
        match self {
            Kind::Cookbook => 64 * 1024,
            Kind::Recipe => 32 * 1024,
            Kind::Photo => 68 * 1024,
        }
    }

    /// The most body bytes a slot of this kind keeps.
    pub const fn capacity(self) -> usize {
        self.size() - HEADER
    }

    /// The index of this kind's first slot.
    const fn first(self) -> usize {
        match self {
            Kind::Cookbook => 0,
            Kind::Recipe => 2,
            Kind::Photo => 34,
        }
    }

    /// Where this kind's first slot starts in the region.
    const fn base(self) -> usize {
        match self {
            Kind::Cookbook => 0,
            Kind::Recipe => 128 * 1024,
            Kind::Photo => 1152 * 1024,
        }
    }

    fn range(self) -> core::ops::Range<usize> {
        self.first()..self.first() + self.slots()
    }

    fn offset(self, slot: usize) -> usize {
        self.base() + (slot - self.first()) * self.size()
    }
}

/// The region. Offsets are bytes from its start.
pub trait Flash {
    type Error;

    /// The region's size in bytes.
    fn size(&self) -> usize;

    /// Erases the [`SECTOR`] at `offset`, a multiple of it, to `0xFF`.
    fn erase(&mut self, offset: usize) -> Result<(), Self::Error>;

    /// Writes `bytes` at `offset`, onto erased bytes, at any alignment.
    fn write(&mut self, offset: usize, bytes: &[u8]) -> Result<(), Self::Error>;

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Flash(E),
    /// The region is smaller than [`USED`].
    Region,
    /// The caller's buffer is shorter than the stored body.
    Buffer,
    /// A step was given a body other than the one the write began with.
    Body,
}

/// A slot's entry in the index. An empty slot has a write count of 0; a written one, more.
#[derive(Clone, Copy, Default)]
struct Entry {
    key: u64,
    hash: u32,
    len: u32,
    writes: u32,
    crc: u32,
}

/// Which slots hold what, read from the headers at start, and the write that is open.
pub struct Cache {
    entries: [Entry; SLOTS],
    /// The write count the next write takes.
    writes: u32,
    write: Option<Write>,
}

#[derive(Clone, Copy)]
struct Write {
    slot: usize,
    header: Header,
    /// The next sector to erase and fill.
    sector: usize,
}

/// How far a [`Cache::step`] got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    More,
    Done,
}

impl Cache {
    /// Reads every slot's header. Reads nothing else, so it is quick.
    pub fn open<F: Flash>(flash: &mut F) -> Result<Cache, Error<F::Error>> {
        if flash.size() < USED {
            return Err(Error::Region);
        }
        let mut cache = Cache {
            entries: [Entry::default(); SLOTS],
            writes: 1,
            write: None,
        };
        let mut raw = [0; HEADER];
        for kind in Kind::ALL {
            for slot in kind.range() {
                flash
                    .read(kind.offset(slot), &mut raw)
                    .map_err(Error::Flash)?;
                if let Some(h) = decode(&raw).filter(|h| h.kind == kind && h.len <= kind.capacity())
                {
                    cache.keep(slot, &h);
                }
            }
        }
        Ok(cache)
    }

    /// The `hash` of the message held for `key`, if any.
    pub fn hash(&self, kind: Kind, key: u64) -> Option<u32> {
        Some(self.entries[self.slot_of(kind, key)?].hash)
    }

    /// Copies the body held for `key` into `out` and returns its length, or `None` if there is
    /// none or its checksum fails; a slot that fails is dropped.
    pub fn read<F: Flash>(
        &mut self,
        flash: &mut F,
        kind: Kind,
        key: u64,
        out: &mut [u8],
    ) -> Result<Option<usize>, Error<F::Error>> {
        let Some(slot) = self.slot_of(kind, key) else {
            return Ok(None);
        };
        let e = self.entries[slot];
        let len = e.len as usize;
        let out = out.get_mut(..len).ok_or(Error::Buffer)?;
        flash
            .read(kind.offset(slot) + HEADER, out)
            .map_err(Error::Flash)?;
        if crc::crc32(out) != e.crc {
            // Erased too, or it would come back at every start.
            self.entries[slot] = Entry::default();
            flash.erase(kind.offset(slot)).map_err(Error::Flash)?;
            return Ok(None);
        }
        Ok(Some(len))
    }

    /// Starts writing `body` as `key`'s message at `hash`; `false` if it is longer than the
    /// kind's [`Kind::capacity`]. Nothing changes until the first [`step`](Cache::step), which
    /// drops what the slot held. A write that was open ends where it is, its slot empty if it
    /// had stepped.
    #[must_use]
    pub fn begin(&mut self, kind: Kind, key: u64, hash: u32, body: &[u8]) -> bool {
        if body.len() > kind.capacity() {
            return false;
        }
        // An empty slot has the lowest count, so it goes before the oldest written.
        let slot = self.slot_of(kind, key).unwrap_or_else(|| {
            let oldest = kind.range().min_by_key(|&s| self.entries[s].writes);
            oldest.expect("a kind has slots")
        });
        let header = Header {
            kind,
            key,
            hash,
            len: body.len(),
            writes: self.writes,
            body_crc: crc::crc32(body),
        };
        self.write = Some(Write {
            slot,
            header,
            sector: 0,
        });
        true
    }

    /// Whether a write is open: [`step`](Cache::step) has work left.
    pub fn writing(&self) -> bool {
        self.write.is_some()
    }

    /// Does one sector of the open write: erases it and writes its part of `body`, the same
    /// one `begin` was given. The step after the last sector writes the header and makes the
    /// message findable. An error ends the write; the slot is empty once a sector is erased.
    /// `Done` with no write open.
    pub fn step<F: Flash>(&mut self, flash: &mut F, body: &[u8]) -> Result<Step, Error<F::Error>> {
        let Some(mut write) = self.write.take() else {
            return Ok(Step::Done);
        };
        let h = write.header;
        if body.len() != h.len {
            return Err(Error::Body);
        }
        let at = h.kind.offset(write.slot);
        let start = write.sector * SECTOR;
        if start < HEADER + h.len {
            self.entries[write.slot] = Entry::default();
            flash.erase(at + start).map_err(Error::Flash)?;
            let lo = start.max(HEADER);
            let hi = (start + SECTOR).min(HEADER + h.len);
            if lo < hi {
                flash
                    .write(at + lo, &body[lo - HEADER..hi - HEADER])
                    .map_err(Error::Flash)?;
            }
            write.sector += 1;
            self.write = Some(write);
            return Ok(Step::More);
        }
        if crc::crc32(body) != h.body_crc {
            return Err(Error::Body);
        }
        flash.write(at, &encode(&h)).map_err(Error::Flash)?;
        self.keep(write.slot, &h);
        Ok(Step::Done)
    }

    /// Puts the whole message under `h` at `slot` in the index.
    fn keep(&mut self, slot: usize, h: &Header) {
        self.entries[slot] = Entry {
            key: h.key,
            hash: h.hash,
            len: h.len as u32,
            writes: h.writes,
            crc: h.body_crc,
        };
        self.writes = self.writes.max(h.writes.saturating_add(1));
    }

    fn slot_of(&self, kind: Kind, key: u64) -> Option<usize> {
        kind.range()
            .find(|&s| self.entries[s].writes != 0 && self.entries[s].key == key)
    }
}

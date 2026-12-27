//! Slots in flash for what the add-on sends, so a cookbook, a recipe or a photo opens with the
//! link down.
//!
//! A slot is a [`HEADER`]-byte header followed by the message's bytes as they arrived. Every
//! slot is [`SLOT`] bytes, room for the largest message, so a slot's place is its index
//! alone: one slot for the cookbook, 32 for recipes and 32 for photos, 4.6 MB of the 12 MB
//! region.
//!
//! A write goes a sector per [`Cache::step`]: each step erases one sector and writes its part
//! of the body, and the last step writes the header. The first erase takes the old header
//! with it, so a power cut at any point leaves the slot empty or whole. A slot whose header
//! fails its checksum reads as empty, and so does one of another format. The body's checksum
//! is checked when it is read, not at [`Cache::open`]: a slot that fails is dropped then, so
//! [`Cache::etag`] can name a message that [`Cache::read`] will not give.
//!
//! A write takes the slot of the same key, else an empty slot, else the oldest written. A
//! rewrite erases the copy it replaces first: cut short, the key is gone until it is sent
//! again.

#![no_std]
#![forbid(unsafe_code)]

mod crc;
mod header;

use core::ops::Range;

use header::{Header, decode, encode};

/// The flash's erase sector.
pub const SECTOR: usize = 4096;

/// The bytes of a slot's header; the body follows.
pub const HEADER: usize = header::LEN;

/// The bytes of a slot, header included: room for the largest message kept, in whole sectors.
/// A write touches only the sectors its message covers, so the room costs flash and no time.
pub const SLOT: usize = 72 * 1024;

/// The most body bytes a slot holds.
pub const CAPACITY: usize = SLOT - HEADER;

const SLOTS: usize = 65;

/// The layout version. A slot of another one reads as empty.
const FORMAT: u32 = 1;

/// What a slot holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Cookbook,
    Recipe,
    Photo,
}

impl Kind {
    fn slots(self) -> Range<usize> {
        match self {
            Kind::Cookbook => 0..1,
            Kind::Recipe => 1..33,
            Kind::Photo => 33..SLOTS,
        }
    }
}

/// The region. Offsets are bytes from its start.
pub trait Flash {
    type Error;

    /// Erases the [`SECTOR`] at `offset`, a multiple of it, to `0xFF`.
    fn erase(&mut self, offset: usize) -> Result<(), Self::Error>;

    /// Writes `bytes` at `offset`, onto erased bytes, at any alignment.
    fn write(&mut self, offset: usize, bytes: &[u8]) -> Result<(), Self::Error>;

    fn read(&mut self, offset: usize, buf: &mut [u8]) -> Result<(), Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Flash(E),
    /// The caller's buffer is shorter than the stored body.
    Buffer,
    /// A step was given a body of another length than the write began with.
    Body,
}

/// Which slots hold what, read from the headers at start, and the write that is open.
pub struct Cache {
    slots: [Header; SLOTS],
    /// The order the next write takes.
    next: u32,
    write: Option<Write>,
}

#[derive(Clone, Copy)]
struct Write {
    slot: usize,
    header: Header,
    /// The next sector to erase and fill.
    sector: usize,
}

impl Cache {
    /// Reads every slot's header. Reads nothing else, so it is quick.
    pub fn open<F: Flash>(flash: &mut F) -> Result<Cache, F::Error> {
        let mut cache = Cache {
            slots: [Header::default(); SLOTS],
            next: 1,
            write: None,
        };
        let mut raw = [0; HEADER];
        for slot in 0..SLOTS {
            flash.read(slot * SLOT, &mut raw)?;
            if let Some(h) = decode(&raw).filter(|h| h.len as usize <= CAPACITY) {
                cache.keep(slot, h);
            }
        }
        Ok(cache)
    }

    /// The `etag` of the message held for `key`, if any.
    pub fn etag(&self, kind: Kind, key: u64) -> Option<u32> {
        Some(self.slots[self.slot_of(kind, key)?].etag)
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
        let h = self.slots[slot];
        let out = out.get_mut(..h.len as usize).ok_or(Error::Buffer)?;
        flash
            .read(slot * SLOT + HEADER, out)
            .map_err(Error::Flash)?;
        if crc::crc32(out) != h.crc {
            // Erased too, or it would come back at every start.
            self.slots[slot] = Header::default();
            flash.erase(slot * SLOT).map_err(Error::Flash)?;
            return Ok(None);
        }
        Ok(Some(out.len()))
    }

    /// Starts writing `key`'s message of `len` bytes at `etag`, in place of any open write;
    /// `false` if it is longer than [`CAPACITY`]. Nothing changes until the first
    /// [`step`](Cache::step), which drops what the slot held.
    #[must_use]
    pub fn begin(&mut self, kind: Kind, key: u64, etag: u32, len: usize) -> bool {
        // An empty slot has the lowest order, so it goes before the oldest written.
        let slot = self.slot_of(kind, key).unwrap_or_else(|| {
            let oldest = kind.slots().min_by_key(|&s| self.slots[s].order);
            oldest.expect("a kind has slots")
        });
        let header = Header {
            key,
            etag,
            len: len as u32,
            order: self.next,
            crc: 0,
        };
        self.write = (len <= CAPACITY).then_some(Write {
            slot,
            header,
            sector: 0,
        });
        self.writing()
    }

    /// Whether a write is open: [`step`](Cache::step) has work left.
    pub fn writing(&self) -> bool {
        self.write.is_some()
    }

    /// Does one sector of the open write, if any: erases it and writes its part of `body`.
    /// The step after the last sector writes the header and makes the message findable. An
    /// error ends the write; the slot is empty once a sector is erased.
    pub fn step<F: Flash>(&mut self, flash: &mut F, body: &[u8]) -> Result<(), Error<F::Error>> {
        let Some(mut write) = self.write.take() else {
            return Ok(());
        };
        let mut h = write.header;
        if body.len() != h.len as usize {
            return Err(Error::Body);
        }
        let at = write.slot * SLOT;
        let start = write.sector * SECTOR;
        let end = HEADER + body.len();
        if start < end {
            self.slots[write.slot] = Header::default();
            flash.erase(at + start).map_err(Error::Flash)?;
            let lo = start.max(HEADER);
            let hi = (start + SECTOR).min(end);
            if lo < hi {
                flash
                    .write(at + lo, &body[lo - HEADER..hi - HEADER])
                    .map_err(Error::Flash)?;
            }
            write.sector += 1;
            self.write = Some(write);
            return Ok(());
        }
        // Summed here, in the one step with no erase, and not on arrival.
        h.crc = crc::crc32(body);
        flash.write(at, &encode(&h)).map_err(Error::Flash)?;
        self.keep(write.slot, h);
        Ok(())
    }

    /// Puts the whole message under `h` at `slot` in the index.
    fn keep(&mut self, slot: usize, h: Header) {
        self.slots[slot] = h;
        self.next = self.next.max(h.order.saturating_add(1));
    }

    fn slot_of(&self, kind: Kind, key: u64) -> Option<usize> {
        kind.slots()
            .find(|&s| self.slots[s].order != 0 && self.slots[s].key == key)
    }
}

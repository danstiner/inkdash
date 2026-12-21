//! Slots in flash for what the add-on sends, so a cookbook, a recipe or a photo opens with the
//! link down.
//!
//! The region holds fixed slots: 2 of 64 KiB for cookbooks, 32 of 32 KiB for recipes and 32 of
//! 68 KiB for photos, 3.25 MB in all. A slot is a [`HEADER`]-byte header (format, kind, key,
//! `rev`, length, a write count and two checksums) followed by the message's bytes as they
//! arrived.
//!
//! A write goes a sector per [`Cache::step`]: each step erases one sector and writes its part
//! of the body, and the last step writes the header. The first erase takes the old header
//! with it, so a power cut at any point leaves the slot empty or whole. A slot whose header
//! fails its checksum reads as empty, and so does one of another format. The body's checksum
//! is checked when it is read, and a slot that fails is dropped.
//!
//! A write takes the slot of the same key, else an empty slot, else the oldest written; the
//! slot the caller names as on screen is never the one given up. The index is a fixed array
//! built by [`Cache::open`], and nothing allocates after that.

#![no_std]
#![forbid(unsafe_code)]

#[cfg(test)]
extern crate std;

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
    fn from_u8(n: u8) -> Option<Kind> {
        [Kind::Cookbook, Kind::Recipe, Kind::Photo]
            .into_iter()
            .find(|k| *k as u8 == n)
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

    fn of_slot(slot: usize) -> Kind {
        [Kind::Cookbook, Kind::Recipe, Kind::Photo]
            .into_iter()
            .find(|k| k.range().contains(&slot))
            .expect("slot below SLOTS")
    }
}

/// The region. Offsets are bytes from its start.
pub trait Flash {
    type Error;

    /// The region's size in bytes.
    fn len(&self) -> usize;

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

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
    /// A step was given a body other than the one the write began with, or came after `Done`.
    Misuse,
}

/// Why [`Cache::begin`] refused.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The body is longer than the kind's [`Kind::capacity`].
    TooLong,
    /// An earlier write is still open: finish it or [`abandon`](Cache::abandon) it.
    Busy,
}

/// What a slot says about its message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meta {
    pub rev: u32,
    pub len: usize,
}

/// A slot's entry in the index; `used` is false for an empty slot.
#[derive(Clone, Copy, Default)]
struct Entry {
    used: bool,
    key: u64,
    rev: u32,
    len: u32,
    writes: u32,
    crc: u32,
}

/// Which slots hold what, read from the headers at start.
pub struct Cache {
    entries: [Entry; SLOTS],
    /// The write count the next write takes.
    writes: u32,
    /// A write is open, so no other may start.
    busy: bool,
}

/// A write in progress, for [`Cache::step`].
#[derive(Debug)]
pub struct Write {
    slot: usize,
    header: Header,
    /// The next sector to erase and fill.
    sector: usize,
    sectors: usize,
    done: bool,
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
        if flash.len() < USED {
            return Err(Error::Region);
        }
        let mut cache = Cache {
            entries: [Entry::default(); SLOTS],
            writes: 1,
            busy: false,
        };
        let mut raw = [0; HEADER];
        for slot in 0..SLOTS {
            let kind = Kind::of_slot(slot);
            flash
                .read(kind.offset(slot), &mut raw)
                .map_err(Error::Flash)?;
            let Some(h) = decode(&raw).filter(|h| h.kind == kind && h.len <= kind.capacity())
            else {
                continue;
            };
            // Two slots with one key: the later write is the one that counts.
            let twin = kind
                .range()
                .find(|&s| cache.entries[s].used && cache.entries[s].key == h.key);
            if let Some(s) = twin {
                // The loser is erased, so it cannot come back when the winner is evicted.
                let loser = if cache.entries[s].writes > h.writes {
                    slot
                } else {
                    s
                };
                flash.erase(kind.offset(loser)).map_err(Error::Flash)?;
                if loser == slot {
                    continue;
                }
                cache.entries[s].used = false;
            }
            cache.entries[slot] = Entry {
                used: true,
                key: h.key,
                rev: h.rev,
                len: h.len as u32,
                writes: h.writes,
                crc: h.body_crc,
            };
            cache.writes = cache.writes.max(h.writes.saturating_add(1));
        }
        Ok(cache)
    }

    /// The `rev` and length of the message held for `key`, if any.
    pub fn find(&self, kind: Kind, key: u64) -> Option<Meta> {
        let e = &self.entries[self.slot_of(kind, key)?];
        Some(Meta {
            rev: e.rev,
            len: e.len as usize,
        })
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
            // Erased too, or it would come back at every start and hide an older copy.
            self.entries[slot].used = false;
            flash.erase(kind.offset(slot)).map_err(Error::Flash)?;
            return Ok(None);
        }
        Ok(Some(len))
    }

    /// Starts writing `body` as `key`'s message at `rev`. `on_screen` is the message being
    /// shown, whose slot is never taken. One write is open at a time. Nothing changes until
    /// the first [`step`](Cache::step), which drops what the slot held.
    pub fn begin(
        &mut self,
        kind: Kind,
        key: u64,
        rev: u32,
        body: &[u8],
        on_screen: Option<(Kind, u64)>,
    ) -> Result<Write, Refused> {
        if self.busy {
            return Err(Refused::Busy);
        }
        if body.len() > kind.capacity() {
            return Err(Refused::TooLong);
        }
        let shown = on_screen.and_then(|(k, key)| self.slot_of(k, key));
        let same = self.slot_of(kind, key).filter(|s| Some(*s) != shown);
        let slot = same
            .or_else(|| kind.range().find(|&s| !self.entries[s].used))
            .or_else(|| {
                kind.range()
                    .filter(|&s| Some(s) != shown)
                    .min_by_key(|&s| self.entries[s].writes)
            })
            .expect("a kind has two slots and one is on screen at most");
        self.busy = true;
        let writes = self.writes;
        self.writes = writes.saturating_add(1);
        Ok(Write {
            slot,
            header: Header {
                kind,
                key,
                rev,
                len: body.len(),
                writes,
                body_crc: crc::crc32(body),
            },
            sector: 0,
            sectors: (HEADER + body.len()).div_ceil(SECTOR),
            done: false,
        })
    }

    /// Ends a write that will not be finished, so another can begin. The slot may be empty.
    pub fn abandon(&mut self, _write: Write) {
        self.busy = false;
    }

    /// Does one sector of the write: erases it and writes its part of `body`, the same one
    /// `begin` was given. The last step writes the header and makes the message findable.
    /// An error leaves the slot empty or, once the header is written, whole, and ends the
    /// write.
    pub fn step<F: Flash>(
        &mut self,
        flash: &mut F,
        write: &mut Write,
        body: &[u8],
    ) -> Result<Step, Error<F::Error>> {
        if write.done || body.len() != write.header.len {
            return Err(Error::Misuse);
        }
        let r = self.step_inner(flash, write, body);
        if r.is_err() {
            write.done = true;
            self.busy = false;
        }
        r
    }

    fn step_inner<F: Flash>(
        &mut self,
        flash: &mut F,
        write: &mut Write,
        body: &[u8],
    ) -> Result<Step, Error<F::Error>> {
        let h = write.header;
        let at = h.kind.offset(write.slot);
        if write.sector < write.sectors {
            let start = write.sector * SECTOR;
            if write.sector == 0 {
                self.entries[write.slot].used = false;
            }
            flash.erase(at + start).map_err(Error::Flash)?;
            let lo = start.max(HEADER);
            let hi = (start + SECTOR).min(HEADER + h.len);
            if lo < hi {
                flash
                    .write(at + lo, &body[lo - HEADER..hi - HEADER])
                    .map_err(Error::Flash)?;
            }
            write.sector += 1;
            return Ok(Step::More);
        }
        if crc::crc32(body) != h.body_crc {
            return Err(Error::Misuse);
        }
        flash.write(at, &encode(&h)).map_err(Error::Flash)?;
        write.done = true;
        self.busy = false;
        let older = h
            .kind
            .range()
            .find(|&s| s != write.slot && self.entries[s].used && self.entries[s].key == h.key);
        self.entries[write.slot] = Entry {
            used: true,
            key: h.key,
            rev: h.rev,
            len: h.len as u32,
            writes: h.writes,
            crc: h.body_crc,
        };
        // The slot that was on screen holds the key's older copy; erased, it cannot return.
        if let Some(s) = older {
            self.entries[s].used = false;
            flash.erase(h.kind.offset(s)).map_err(Error::Flash)?;
        }
        Ok(Step::Done)
    }

    fn slot_of(&self, kind: Kind, key: u64) -> Option<usize> {
        kind.range()
            .find(|&s| self.entries[s].used && self.entries[s].key == key)
    }
}

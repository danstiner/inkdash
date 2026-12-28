//! A cache in flash for what the add-on sends, so a cookbook, a recipe or a photo opens with
//! the link down.
//!
//! The region is two index sectors, then [`SLOTS`] slots of [`SLOT`] bytes, each a message's
//! bytes as they arrived. The index says what every slot holds: its key, `etag`, length and
//! checksum, and when it was last read. It is kept in memory, where a read marks its slot,
//! and goes to flash whole at the end of each write, to the two sectors in turn. The
//! newer whole one is the index at start, so a power cut during one leaves the one before,
//! and what was read since the last write is forgotten.
//!
//! A write takes the slot of the same key, else an empty slot, else the least recently used.
//! It goes a sector per [`Cache::step`]: each step erases one sector and writes its part of
//! the body, and the last step writes the index. Cut short, the index on flash still names
//! what the slot held. A body's checksum is checked when it is read, and a slot that fails is
//! dropped then, so [`Cache::etag`] can name a message that [`Cache::read`] will not give.

#![no_std]
#![forbid(unsafe_code)]

mod index;

use index::Entry;

/// The flash's erase sector.
pub const SECTOR: usize = 4096;

/// The bytes of a slot: room for the largest message kept, in whole sectors. A write touches
/// only the sectors its message covers, so the room costs flash and no time. A picture that
/// fills a middle slot of the screen, 504 x 756 at 4 bits a pixel, is 186 KiB before it is
/// compressed, so it fits whatever it shows.
pub const SLOT: usize = 192 * 1024;

pub const SLOTS: usize = 32;

/// Where the slots start: after the index's two sectors.
const SLOTS_AT: usize = 2 * SECTOR;

/// The bytes of the region.
pub const REGION: usize = SLOTS_AT + SLOTS * SLOT;

/// The layout version, the index's first bytes whatever the layout: an index of another one
/// reads as none, and a build that must keep what an older one held can tell them apart.
const FORMAT: u32 = 1;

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

/// The index, and the write that is open.
pub struct Cache {
    entries: [Entry; SLOTS],
    /// The count of reads, a write being the end of one: the `last_read` of the next.
    reads: u32,
    /// The sequence of the index on flash. The next one goes to the other sector.
    sequence: u32,
    write: Option<Write>,
}

#[derive(Clone, Copy)]
struct Write {
    slot: usize,
    entry: Entry,
    /// The next sector to erase and fill.
    sector: usize,
}

impl Cache {
    /// Reads the index's two sectors and nothing else, so it is quick.
    pub fn open<F: Flash>(flash: &mut F) -> Result<Cache, F::Error> {
        let mut cache = Cache {
            entries: [Entry::default(); SLOTS],
            reads: 0,
            sequence: 0,
            write: None,
        };
        let mut raw = [0; index::LEN];
        for sector in 0..2 {
            flash.read(sector * SECTOR, &mut raw)?;
            if let Some((sequence, entries)) = index::decode(&raw)
                && sequence > cache.sequence
            {
                (cache.sequence, cache.entries) = (sequence, entries);
            }
        }
        cache.reads = cache.entries.iter().map(|e| e.last_read).max().unwrap_or(0);
        Ok(cache)
    }

    /// The `etag` of the message held for `key`, if any.
    pub fn etag(&self, key: u64) -> Option<u32> {
        Some(self.entries[self.slot_of(key)?].etag)
    }

    /// Copies the body held for `key` into `out` and returns its length, or `None` if there is
    /// none or its checksum fails; a slot that fails is dropped.
    pub fn read<F: Flash>(
        &mut self,
        flash: &mut F,
        key: u64,
        out: &mut [u8],
    ) -> Result<Option<usize>, Error<F::Error>> {
        let Some(slot) = self.slot_of(key) else {
            return Ok(None);
        };
        let entry = self.entries[slot];
        let out = out.get_mut(..entry.len as usize).ok_or(Error::Buffer)?;
        flash
            .read(SLOTS_AT + slot * SLOT, out)
            .map_err(Error::Flash)?;
        if crc32fast::hash(out) != entry.crc {
            self.entries[slot] = Entry::default();
            return Ok(None);
        }
        self.entries[slot].last_read = self.next_read();
        Ok(Some(out.len()))
    }

    /// Starts writing `key`'s message of `len` bytes at `etag`, in place of any open write;
    /// `false` if it is longer than [`SLOT`]. Nothing changes until the first
    /// [`step`](Cache::step), which drops what the slot held.
    #[must_use]
    pub fn begin(&mut self, key: u64, etag: u32, len: usize) -> bool {
        // An empty slot has the lowest `last_read`, so it goes before any that holds a message.
        let slot = self.slot_of(key).unwrap_or_else(|| {
            let least = (0..SLOTS).min_by_key(|&s| self.entries[s].last_read);
            least.expect("there are slots")
        });
        let entry = Entry {
            key,
            etag,
            len: len as u32,
            crc: 0,
            last_read: 0,
        };
        self.write = (len <= SLOT).then_some(Write {
            slot,
            entry,
            sector: 0,
        });
        self.writing()
    }

    /// Whether a write is open: [`step`](Cache::step) has work left.
    pub fn writing(&self) -> bool {
        self.write.is_some()
    }

    /// Does one sector of the open write, if any: erases it and writes its part of `body`.
    /// The step after the last sector writes the index and makes the message findable. An
    /// error ends the write; the slot is empty once a sector is erased.
    pub fn step<F: Flash>(&mut self, flash: &mut F, body: &[u8]) -> Result<(), Error<F::Error>> {
        let Some(mut write) = self.write.take() else {
            return Ok(());
        };
        if body.len() != write.entry.len as usize {
            return Err(Error::Body);
        }
        let start = write.sector * SECTOR;
        if start < body.len() {
            self.entries[write.slot] = Entry::default();
            let at = SLOTS_AT + write.slot * SLOT + start;
            flash.erase(at).map_err(Error::Flash)?;
            let end = (start + SECTOR).min(body.len());
            flash.write(at, &body[start..end]).map_err(Error::Flash)?;
            write.sector += 1;
            self.write = Some(write);
            return Ok(());
        }
        write.entry.crc = crc32fast::hash(body);
        write.entry.last_read = self.next_read();
        self.entries[write.slot] = write.entry;
        // The other sector, so the index on flash stays whole until this one is.
        let sequence = self.sequence + 1;
        let at = sequence as usize % 2 * SECTOR;
        let written = flash
            .erase(at)
            .and_then(|()| flash.write(at, &index::encode(sequence, &self.entries)));
        match written {
            Ok(()) => self.sequence = sequence,
            // The message is not held, and the next write tries the same sector.
            Err(_) => self.entries[write.slot] = Entry::default(),
        }
        written.map_err(Error::Flash)
    }

    /// Counts a read, or the write that ends one.
    fn next_read(&mut self) -> u32 {
        self.reads = self.reads.saturating_add(1);
        self.reads
    }

    fn slot_of(&self, key: u64) -> Option<usize> {
        let held = |e: &Entry| e.last_read != 0 && e.key == key;
        self.entries.iter().position(held)
    }
}

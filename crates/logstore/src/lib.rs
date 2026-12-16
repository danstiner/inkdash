//! A ring of log records over a byte slice the caller owns.
//!
//! The store never grows and never allocates. It keeps the newest records that fit; when it is
//! full, the oldest record is dropped and counted. Every record has a number, which rises by
//! one for each record pushed and is never reused within one store, and a check over the
//! record's bytes. A store started afresh, after unreadable bytes or a change of layout or
//! size, numbers from the start again. So does a store whose numbers have run out, after
//! 2^32 - 1 records: it drops every record held and takes the next id, so that a reader sees
//! a new store.
//!
//! A record counts only once the store's header, which has its own check and is written to
//! one of two slots in turn, names it. A write stopped at any byte leaves the store as it was
//! or with the whole change, never a half record: a torn header fails its CRC-16 and the other
//! slot is used, though a CRC-16 misses a torn header with a small chance. A push that needs
//! room first publishes the drop of one or more oldest records and only then writes the new
//! one, so a stop in between leaves the store without those records and without the new one.
//! Opening a slice that holds a store from an earlier run keeps its records and starts a new
//! boot.
//!
//! A record that fails its check, whether found on open, while a batch is read, when an
//! acknowledgement reaches it or when room is made, cannot be trusted, nor can the lengths
//! after it. The store then drops every record it holds. Those numbered at or above the
//! acknowledged mark are counted as lost, and numbering carries on from the next number. So
//! the records held are always one run of consecutive numbers, `next - len .. next`, and
//! every count is exact. A write stopped at any byte never produces such damage, since the
//! header names a record only after it is written; records are lost this way only when the
//! memory was really corrupted.

#![no_std]
#![forbid(unsafe_code)]

#[cfg(test)]
extern crate std;

mod batch;
mod ring;
mod slot;
#[cfg(test)]
mod tests;

pub use batch::{Batch, Line, Lines};

use core::ops::Range;

use ring::{Cut, REC_HEAD, Rec, read_rec, write_rec};
use slot::{RING_START, SLOT_LEN, State};

/// The most text a record keeps, in bytes. A longer text is cut and ends with a marker that
/// says how many bytes were cut, so the stored text, marker included, is never longer.
pub const MAX_TEXT: usize = 240;

/// The smallest slice [`Store::open`] accepts.
pub const MIN_BYTES: usize = RING_START + 4 * (REC_HEAD + MAX_TEXT);

/// The largest slice [`Store::open`] accepts, so that sums of ring positions fit a `u32`.
pub const MAX_BYTES: usize = (u32::MAX / 2) as usize;

/// What [`Store::open`] found in the bytes it was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opened {
    /// The bytes held no store this build can read, so a new, empty one was started. This
    /// covers garbage, zeroes, 0xFF, another layout version and another size.
    Fresh,
    /// The bytes held a store from an earlier boot. Its records are kept.
    Kept {
        /// How many records were kept.
        records: u32,
        /// How many records were dropped because one of them failed its check: all that
        /// were held, since a damaged record drops every record.
        damaged: u32,
    },
}

/// A ring of log records.
pub struct Store<'a> {
    buf: &'a mut [u8],
    state: State,
    /// Which of the two header slots holds `state`.
    slot: usize,
    /// How many more bytes may be written, when a test stops the writes short.
    #[cfg(test)]
    writes_left: Option<usize>,
    #[cfg(test)]
    written: usize,
}

/// Told each range of the slice right after it is written. See [`Store::push_with`].
type OnWrite<'s> = &'s mut dyn FnMut(Range<usize>);

impl<'a> Store<'a> {
    /// Opens the store held in `buf`, or starts a new one if it holds none this build can
    /// read. A kept store gets the next boot number and keeps its own id, ignoring `id`. A new
    /// store takes `id`, which the caller draws at random, so that a reader can tell a new
    /// store from the old one by [`Store::id`].
    ///
    /// # Panics
    ///
    /// Panics if `buf` is shorter than [`MIN_BYTES`] or longer than [`MAX_BYTES`].
    pub fn open(buf: &'a mut [u8], id: u32) -> (Self, Opened) {
        Self::open_with(buf, id, &mut |_| {})
    }

    /// Opens the store like [`Store::open`] and calls `sync` with each range of `buf` it
    /// writes, right after writing it and in the order written, so that a caller whose slice
    /// sits behind a write-back cache can write each range back before the next is made. A
    /// range is never joined with another.
    ///
    /// # Panics
    ///
    /// Panics as [`Store::open`] does.
    pub fn open_with(
        buf: &'a mut [u8],
        id: u32,
        sync: &mut impl FnMut(Range<usize>),
    ) -> (Self, Opened) {
        let sync: OnWrite<'_> = sync;
        check_len(buf.len());
        let cap = (buf.len() - RING_START) as u32;
        let a = State::decode(&buf[..SLOT_LEN], cap);
        let b = State::decode(&buf[SLOT_LEN..RING_START], cap);
        let found = match (a, b) {
            (Some(a), Some(b)) if b.generation.wrapping_sub(a.generation) as i32 > 0 => {
                Some((b, 1))
            }
            (Some(a), _) => Some((a, 0)),
            (None, Some(b)) => Some((b, 1)),
            (None, None) => None,
        };
        let mut store = Self {
            buf,
            state: State::default(),
            slot: 1,
            #[cfg(test)]
            writes_left: tests::OPEN_LIMIT.get(),
            #[cfg(test)]
            written: 0,
        };
        let opened = match found {
            None => {
                store.put(0, &[0; RING_START], sync);
                store.state = State::fresh(id);
                Opened::Fresh
            }
            Some((state, slot)) => {
                store.state = state;
                store.slot = slot;
                let damaged = store.verify();
                store.state.boot = state.boot.saturating_add(1);
                Opened::Kept {
                    records: store.state.count,
                    damaged,
                }
            }
        };
        store.publish(sync);
        (store, opened)
    }

    /// Adds a record, cutting its text to [`MAX_TEXT`] bytes if it is longer, and returns its
    /// number. If the store is full, the oldest records are dropped and counted as lost. The
    /// `level` is the caller's own code and is kept as given.
    ///
    /// If the numbers have run out, after 2^32 - 1 records, the store starts afresh first, as
    /// a new store: every record held is dropped, boot is 1, the lost count and the
    /// acknowledged mark are 0, numbering begins again at 0, and the store id becomes the next
    /// one (wrapping), so that readers see a new store by [`Batch::store`].
    pub fn push(&mut self, level: u8, text: &str) -> u32 {
        self.push_with(level, text, text.len(), &mut |_| {})
    }

    /// Adds a record like [`Store::push`], for a line that is `full_len` bytes long of which
    /// the caller has only `text`, its start. The marker of a cut line counts the bytes of the
    /// whole line that are not kept, the ones the caller left out included. A `full_len` over
    /// `text.len()` always gives a marker, even if `text` alone would fit.
    ///
    /// Calls `sync` with each range of the slice the push writes, right after writing it and
    /// in the order the store relies on: a header slot that publishes the drop of the oldest
    /// records, if any are dropped; the record, in two ranges if it wraps the end of the ring;
    /// and the header slot that names it. A range is never joined with another, so a caller
    /// whose slice sits behind a write-back cache can write each range back before the next
    /// is made.
    ///
    /// # Panics
    ///
    /// Panics if `full_len` is less than `text.len()`.
    pub fn push_with(
        &mut self,
        level: u8,
        text: &str,
        full_len: usize,
        sync: &mut impl FnMut(Range<usize>),
    ) -> u32 {
        let sync: OnWrite<'_> = sync;
        assert!(
            full_len >= text.len(),
            "a line is at least as long as its start"
        );
        let mut dropped = false;
        if self.state.next.checked_add(1).is_none() {
            self.restart_numbers();
            dropped = true;
        }
        let seq = self.state.next;
        let cut = Cut::new(text, full_len);
        let size = REC_HEAD + cut.len();
        let cap = self.cap();
        while cap - self.state.used < size as u32 {
            self.drop_oldest();
            dropped = true;
        }
        if dropped {
            self.publish(sync);
        }
        let at = self.tail();
        write_rec(self, at, seq, level, &cut, sync);
        self.state.used += size as u32;
        self.state.count += 1;
        self.state.next = seq + 1;
        self.publish(sync);
        seq
    }

    /// Frees every record numbered below `next`. A reader calls it with the id of the store
    /// it last saw in a batch ([`Batch::store`]) and the number after the last record it has
    /// safely kept. The freed records are not counted as lost. The mark never goes down,
    /// except when the store starts afresh. An acknowledgement does nothing if `store` is not
    /// this store's id ([`Store::id`]), since its numbers belong to another store, or if
    /// `next` is above [`Store::next`], since it names numbers this store never had.
    ///
    /// If the oldest record fails its check, every record held is dropped. Those numbered
    /// `next` or higher are counted as lost; those below it were already kept by the reader.
    pub fn acknowledge(&mut self, store: u32, next: u32) {
        self.acknowledge_with(store, next, &mut |_| {});
    }

    /// Acknowledges like [`Store::acknowledge`] and calls `sync` with each range of the slice
    /// it writes, as [`Store::push_with`] does.
    pub fn acknowledge_with(&mut self, store: u32, next: u32, sync: &mut impl FnMut(Range<usize>)) {
        let sync: OnWrite<'_> = sync;
        if store != self.state.id || next > self.state.next {
            return;
        }
        let mut freed = next > self.state.acked;
        self.state.acked = self.state.acked.max(next);
        while self.state.count > 0 {
            match self.head_rec() {
                Some(rec) if rec.seq < next => {
                    self.advance(&rec);
                    freed = true;
                }
                Some(_) => break,
                None => {
                    self.drop_all();
                    freed = true;
                }
            }
        }
        if freed {
            self.publish(sync);
        }
    }

    /// The records numbered `from` or higher, as many as fit `budget` bytes once encoded
    /// (see [`Batch::encoded_len`]) and all of the same boot. The batch is empty if no such
    /// record is held. A record found damaged drops every record held, which are counted
    /// as lost if not acknowledged; the batch is then empty.
    ///
    /// `store` is the id of the store the reader last saw in a batch ([`Batch::store`]), or
    /// `None` if it has seen none yet. A reader with no id starts from the oldest record held.
    /// If `store` is another id than this store's ([`Store::id`]), the store was started
    /// afresh and its numbers began again, so `from` means nothing: the batch starts from the
    /// oldest record held and [`Batch::restarted`] is true. Otherwise, numbers below the
    /// acknowledged mark were delivered, so [`Batch::lost`] counts from the higher of `from`
    /// and the mark.
    ///
    /// # Panics
    ///
    /// Panics if `budget` is less than `2 + MAX_TEXT`, the encoded size of the longest record.
    pub fn batch(&mut self, store: Option<u32>, from: u32, budget: usize) -> Batch<'_> {
        self.batch_with(store, from, budget, &mut |_| {})
    }

    /// Takes a batch like [`Store::batch`] and calls `sync` with each range of the slice it
    /// writes, as [`Store::push_with`] does. Only a batch that drops a damaged record writes.
    ///
    /// # Panics
    ///
    /// Panics as [`Store::batch`] does.
    pub fn batch_with(
        &mut self,
        store: Option<u32>,
        from: u32,
        budget: usize,
        sync: &mut impl FnMut(Range<usize>),
    ) -> Batch<'_> {
        let sync: OnWrite<'_> = sync;
        assert!(
            budget >= 2 + MAX_TEXT,
            "a batch budget must hold the longest record"
        );
        let restarted = store.is_some_and(|id| id != self.state.id);
        let base = if restarted || store.is_none() {
            self.state.acked
        } else {
            from.max(self.state.acked)
        };
        let mut scan = batch::scan(self.ring(), &self.state, base, budget);
        if scan.damaged {
            self.drop_all();
            self.publish(sync);
            scan = batch::scan(self.ring(), &self.state, base, budget);
        }
        Batch::new(self.ring(), scan, base, restarted, self.state.id)
    }

    /// The id the store was started with, kept across reopens.
    pub fn id(&self) -> u32 {
        self.state.id
    }

    /// The boot number: 1 for a new store, including one started afresh because its numbers
    /// ran out, and one more each time a store is kept by [`Store::open`].
    pub fn boot(&self) -> u32 {
        self.state.boot
    }

    /// The number the next record will get.
    pub fn next(&self) -> u32 {
        self.state.next
    }

    /// The acknowledged mark: the highest number passed to [`Store::acknowledge`] for this
    /// store, at most [`Store::next`]; 0 for a new store, including one started afresh because
    /// its numbers ran out. A reader that restarts asks for records from here.
    pub fn acknowledged(&self) -> u32 {
        self.state.acked
    }

    /// How many records are held.
    pub fn len(&self) -> u32 {
        self.state.count
    }

    /// Whether no record is held.
    pub fn is_empty(&self) -> bool {
        self.state.count == 0
    }

    /// How many records were dropped before anyone acknowledged them, since the store was
    /// started: pushed out by newer ones, or damaged. A store started afresh, including one
    /// whose numbers ran out, begins at 0.
    pub fn lost(&self) -> u32 {
        self.state.lost
    }

    /// How many bytes of the ring records occupy.
    pub fn used(&self) -> u32 {
        self.state.used
    }

    /// How many bytes the ring holds in all.
    pub fn capacity(&self) -> u32 {
        self.cap()
    }

    fn cap(&self) -> u32 {
        (self.buf.len() - RING_START) as u32
    }

    fn ring(&self) -> &[u8] {
        &self.buf[RING_START..]
    }

    /// Where the next record goes.
    fn tail(&self) -> u32 {
        (self.state.head + self.state.used) % self.cap()
    }

    fn head_rec(&self) -> Option<Rec> {
        read_rec(self.ring(), self.state.head, self.state.used)
    }

    /// Walks the records held and drops all of them if any fails its check or is not the
    /// number it should be, or if their sizes do not add up to the bytes the header says they
    /// fill. Returns how many were dropped.
    fn verify(&mut self) -> u32 {
        let cap = self.cap();
        let State {
            head,
            used,
            count,
            boot,
            ..
        } = self.state;
        let first = self.state.first();
        let mut off = 0;
        for seen in 0..count {
            let pos = (head + off) % cap;
            match read_rec(self.ring(), pos, used - off) {
                Some(rec) if rec.seq == first + seen && rec.boot <= boot => off += rec.size(),
                _ => return self.drop_all(),
            }
        }
        if off != used {
            return self.drop_all();
        }
        0
    }

    /// Drops every record held. Those numbered at or above the acknowledged mark are counted
    /// as lost; the rest were kept by the reader. Numbering carries on from the next number.
    /// Returns how many were dropped.
    fn drop_all(&mut self) -> u32 {
        let dropped = self.state.count;
        self.state.lost = self.state.lost.saturating_add(self.state.unacknowledged());
        self.state.used = 0;
        self.state.count = 0;
        dropped
    }

    /// Starts the store afresh when the numbers have run out: drops every record held, as
    /// [`Store::drop_all`] does, and then is a new store: boot 1, nothing lost, numbers from 0
    /// with nothing acknowledged, and the next id.
    fn restart_numbers(&mut self) {
        self.drop_all();
        self.state.boot = 1;
        self.state.lost = 0;
        self.state.next = 0;
        self.state.acked = 0;
        self.state.id = self.state.id.wrapping_add(1);
    }

    /// Drops the oldest record as lost, or all of them if the oldest fails its check.
    fn drop_oldest(&mut self) {
        match self.head_rec() {
            Some(rec) => {
                self.advance(&rec);
                self.state.lost = self.state.lost.saturating_add(1);
            }
            None => {
                self.drop_all();
            }
        }
    }

    /// Moves the head past `rec`, the oldest record.
    fn advance(&mut self, rec: &Rec) {
        let size = rec.size();
        self.state.head = (self.state.head + size) % self.cap();
        self.state.used -= size;
        self.state.count -= 1;
    }

    /// Writes the state to the slot not in use, then makes that slot the one in use. Until the
    /// last byte is written the slot fails its check, so the old state stays the one found.
    fn publish(&mut self, sync: OnWrite<'_>) {
        self.state.generation = self.state.generation.wrapping_add(1);
        let slot = self.slot ^ 1;
        let bytes = self.state.encode(self.cap());
        self.put(slot * SLOT_LEN, &bytes, sync);
        self.slot = slot;
    }

    /// Writes `data` to the slice at `at` and reports the range to `sync`. Every write to the
    /// slice goes through here.
    fn put(&mut self, at: usize, data: &[u8], sync: OnWrite<'_>) {
        #[cfg(test)]
        let data = match &mut self.writes_left {
            None => data,
            Some(left) => {
                let n = data.len().min(*left);
                *left -= n;
                &data[..n]
            }
        };
        #[cfg(test)]
        {
            self.written += data.len();
        }
        self.buf[at..at + data.len()].copy_from_slice(data);
        if !data.is_empty() {
            sync(at..at + data.len());
        }
    }

    /// Writes `data` into the ring at `pos`, wrapping at its end.
    fn put_ring(&mut self, pos: u32, data: &[u8], sync: OnWrite<'_>) {
        let cap = self.cap() as usize;
        let pos = pos as usize;
        let first = data.len().min(cap - pos);
        self.put(RING_START + pos, &data[..first], sync);
        self.put(RING_START, &data[first..], sync);
    }
}

/// Panics unless a store's bytes are at least [`MIN_BYTES`] and at most [`MAX_BYTES`].
fn check_len(len: usize) {
    assert!(len >= MIN_BYTES, "a log store needs {MIN_BYTES} bytes");
    assert!(len <= MAX_BYTES, "a log store is at most {MAX_BYTES} bytes");
}

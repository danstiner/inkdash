//! A ring of log records over a byte slice the caller owns.
//!
//! The store never grows and never allocates. It keeps the newest records that fit; when it is
//! full, the oldest record is dropped and counted. Every record has a number, which rises by
//! one for each record pushed and is never reused within one store, and a check over the
//! record's bytes. A store started afresh, after a power loss that left no readable header,
//! unreadable bytes or a change of layout or size, numbers from the start again. The numbers
//! would run out only after 2^32 records, and the store then panics rather than reuse one.
//!
//! A record counts only once the store's header, which has its own check and is written to
//! one of two slots in turn, names it. A write stopped at any byte leaves the store as it was
//! or with the whole change, never a half record: a torn header fails its CRC-16 and the other
//! slot is used, though a CRC-16 misses a torn header with a small chance. A push that needs
//! room first publishes the drop of one or more oldest records and only then writes the new
//! one, so a stop in between leaves the store without those records and without the new one.
//! Opening a slice that holds a store from an earlier run keeps its records and starts a new
//! boot.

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
        /// How many records failed their check and were dropped, with every record after
        /// the first one that failed.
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
    /// The byte ranges written since [`Store::sync_writes`] last ran, in order.
    writes: Writes,
}

/// How many separate ranges of writes are remembered. A push writes a header slot, a record
/// (two ranges when it wraps) and a header slot, so eight is room to spare.
const WRITES: usize = 8;

/// The ranges of the slice written, in the order they were written. A range that touches the
/// one before it joins it.
#[derive(Clone, Copy)]
struct Writes {
    ranges: [(usize, usize); WRITES],
    len: usize,
}

impl Writes {
    fn add(&mut self, start: usize, end: usize) {
        if start == end {
            return;
        }
        match self.len.checked_sub(1) {
            Some(last) if self.ranges[last].1 == start => self.ranges[last].1 = end,
            // Never reached by a push; if it were, one range that covers both is still correct.
            Some(last) if self.len == WRITES => {
                let (s, e) = self.ranges[last];
                self.ranges[last] = (s.min(start), e.max(end));
            }
            _ => {
                self.ranges[self.len] = (start, end);
                self.len += 1;
            }
        }
    }
}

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
            writes: Writes {
                ranges: [(0, 0); WRITES],
                len: 0,
            },
        };
        let opened = match found {
            None => {
                store.put(0, &[0; RING_START]);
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
        store.publish();
        (store, opened)
    }

    /// Adds a record, cutting its text to [`MAX_TEXT`] bytes if it is longer, and returns its
    /// number. If the store is full, the oldest records are dropped and counted as lost. The
    /// `level` is the caller's own code and is kept as given.
    ///
    /// # Panics
    ///
    /// Panics if the store has already numbered 2^32 - 1 records, since a number is never
    /// reused.
    pub fn push(&mut self, level: u8, text: &str) -> u32 {
        self.push_with(level, text, text.len(), &mut |_| {})
    }

    /// Adds a record like [`Store::push`], for a line that is `full_len` bytes long of which
    /// the caller has only `text`, its start. The marker of a cut line counts the bytes of the
    /// whole line that are not kept, the ones the caller left out included. A `full_len` over
    /// `text.len()` always gives a marker, even if `text` alone would fit.
    ///
    /// Then calls `sync` with each range of the slice the push wrote (see
    /// [`Store::sync_writes`]), so that a caller whose slice sits behind a write-back cache
    /// can write those bytes back, in that order.
    ///
    /// # Panics
    ///
    /// Panics if `full_len` is less than `text.len()`, or as [`Store::push`] does.
    pub fn push_with(
        &mut self,
        level: u8,
        text: &str,
        full_len: usize,
        sync: &mut impl FnMut(core::ops::Range<usize>),
    ) -> u32 {
        assert!(
            full_len >= text.len(),
            "a line is at least as long as its start"
        );
        let seq = self.state.next;
        let after = seq
            .checked_add(1)
            .expect("a log store numbers under 2^32 records");
        let cut = Cut::new(text, full_len);
        let size = REC_HEAD + cut.len();
        let cap = self.cap();
        let mut dropped = false;
        while cap - self.state.used < size as u32 {
            self.drop_oldest();
            dropped = true;
        }
        if dropped {
            self.publish();
        }
        let at = self.tail();
        write_rec(self, at, seq, level, &cut);
        self.state.used += size as u32;
        self.state.count += 1;
        self.state.next = after;
        self.publish();
        self.sync_writes(sync);
        seq
    }

    /// Calls `sync` with each range of the slice written since the last call, in the order
    /// the writes were made, and forgets them. [`Store::open`]'s writes are reported by the
    /// first call. In every push the writes go record first and the header slot that names it
    /// last, so a caller that makes each range durable before the next keeps that order.
    pub fn sync_writes(&mut self, sync: &mut impl FnMut(core::ops::Range<usize>)) {
        let Writes { ranges, len } = self.writes;
        self.writes.len = 0;
        for &(start, end) in &ranges[..len] {
            sync(start..end);
        }
    }

    /// Frees every record numbered below `next`. A reader calls it with the number after the
    /// last record it has safely kept. The freed records are not counted as lost. The mark
    /// never goes down and never passes [`Store::next`].
    pub fn acknowledge(&mut self, next: u32) {
        let mark = next.min(self.state.next);
        let mut freed = mark > self.state.acked;
        self.state.acked = self.state.acked.max(mark);
        while self.state.count > 0 {
            match self.head_rec() {
                Some(rec) if rec.seq < next => {
                    self.advance(&rec);
                    freed = true;
                }
                Some(_) => break,
                None => {
                    self.lose_all();
                    freed = true;
                }
            }
        }
        if freed {
            self.publish();
        }
    }

    /// The records numbered `from` or higher, as many as fit `budget` bytes once encoded
    /// (see [`Batch::encoded_len`]) and all of the same boot. The batch is empty if no such
    /// record is held.
    ///
    /// Numbers below the acknowledged mark were delivered, so [`Batch::lost`] counts from the
    /// higher of `from` and the mark. If `from` is above [`Store::next`], the store was
    /// started afresh and its numbers began again: the batch then starts from the oldest
    /// record held and [`Batch::restarted`] is true.
    ///
    /// # Panics
    ///
    /// Panics if `budget` is less than `2 + MAX_TEXT`, the encoded size of the longest record.
    /// A record found damaged ends the walk: it and every record after it are dropped and
    /// counted as lost.
    pub fn batch(&mut self, from: u32, budget: usize) -> Batch<'_> {
        assert!(
            budget >= 2 + MAX_TEXT,
            "a batch budget must hold the longest record"
        );
        let restarted = from > self.state.next;
        let base = if restarted {
            self.state.acked
        } else {
            from.max(self.state.acked)
        };
        let scan = batch::scan(self.ring(), &self.state, base, budget);
        if let Some((off, seen)) = scan.damaged {
            self.truncate(off, seen);
            self.publish();
        }
        Batch::new(self.ring(), scan, base, restarted, self.state.id)
    }

    /// The id the store was started with, kept across reopens.
    pub fn id(&self) -> u32 {
        self.state.id
    }

    /// The boot number: 1 for a new store, and one more each time a store is kept by
    /// [`Store::open`].
    pub fn boot(&self) -> u32 {
        self.state.boot
    }

    /// The number the next record will get.
    pub fn next(&self) -> u32 {
        self.state.next
    }

    /// The acknowledged mark: the highest number passed to [`Store::acknowledge`], at most
    /// [`Store::next`]. A reader that restarts asks for records from here.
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
    /// started: pushed out by newer ones, or damaged.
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

    /// Walks the kept records and drops the first that fails its check, and all after it.
    /// Returns how many were dropped.
    fn verify(&mut self) -> u32 {
        let cap = self.cap();
        let State {
            head,
            used,
            count,
            next,
            boot,
            ..
        } = self.state;
        let mut off = 0;
        let mut seen = 0;
        let mut prev: Option<u32> = None;
        while seen < count {
            let pos = (head + off) % cap;
            match read_rec(self.ring(), pos, used - off) {
                Some(rec)
                    if rec.seq < next && rec.boot <= boot && prev.is_none_or(|p| rec.seq > p) =>
                {
                    prev = Some(rec.seq);
                    off += rec.size();
                    seen += 1;
                }
                _ => break,
            }
        }
        self.truncate(off, seen)
    }

    /// Keeps the first `seen` records, which fill `off` bytes, and drops the rest as lost.
    /// Returns how many were dropped.
    fn truncate(&mut self, off: u32, seen: u32) -> u32 {
        let dropped = self.state.count - seen;
        self.state.used = off;
        self.state.count = seen;
        self.state.lost = self.state.lost.saturating_add(dropped);
        dropped
    }

    /// Drops the oldest record as lost, or all of them if the oldest fails its check.
    fn drop_oldest(&mut self) {
        match self.head_rec() {
            Some(rec) => {
                self.advance(&rec);
                self.state.lost = self.state.lost.saturating_add(1);
            }
            None => self.lose_all(),
        }
    }

    fn lose_all(&mut self) {
        self.truncate(0, 0);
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
    fn publish(&mut self) {
        self.state.generation = self.state.generation.wrapping_add(1);
        let slot = self.slot ^ 1;
        let bytes = self.state.encode(self.cap());
        self.put(slot * SLOT_LEN, &bytes);
        self.slot = slot;
    }

    /// Writes `data` to the slice at `at`. Every write to the slice goes through here.
    fn put(&mut self, at: usize, data: &[u8]) {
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
        self.writes.add(at, at + data.len());
        self.buf[at..at + data.len()].copy_from_slice(data);
    }

    /// Writes `data` into the ring at `pos`, wrapping at its end.
    fn put_ring(&mut self, pos: u32, data: &[u8]) {
        let cap = self.cap() as usize;
        let pos = pos as usize;
        let first = data.len().min(cap - pos);
        self.put(RING_START + pos, &data[..first]);
        self.put(RING_START, &data[first..]);
    }
}

/// Panics unless a store's bytes are at least [`MIN_BYTES`] and at most [`MAX_BYTES`].
fn check_len(len: usize) {
    assert!(len >= MIN_BYTES, "a log store needs {MIN_BYTES} bytes");
    assert!(len <= MAX_BYTES, "a log store is at most {MAX_BYTES} bytes");
}

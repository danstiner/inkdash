//! A batch: the records a reader takes next, from one boot, within a byte budget.

use crate::ring::{Rec, read_head, read_rec, read_size, text_parts};
use crate::slot::State;

/// What walking the records for a batch found.
pub(crate) struct Scan {
    /// The first record of the batch and where it starts in the ring.
    first: Option<(Rec, u32)>,
    records: u32,
    encoded: usize,
    /// The number of the last record of the batch.
    last: u32,
    /// Whether the walk met a damaged record.
    pub damaged: bool,
}

/// Walks the records from the head for the batch at `from` within `budget` bytes. Only the
/// records the batch returns have their check read. Those below `from` are stepped over by
/// the length in their header, which still has to fit the bytes held, and the record that
/// ends the batch, by budget or boot, is judged by its header alone.
pub(crate) fn scan(ring: &[u8], state: &State, from: u32, budget: usize) -> Scan {
    let cap = ring.len() as u32;
    let mut scan = Scan {
        first: None,
        records: 0,
        encoded: 0,
        last: 0,
        damaged: false,
    };
    let (mut off, mut seen) = (0, 0);
    let first = state.first();
    while seen < state.count {
        let pos = (state.head + off) % cap;
        if first + seen < from {
            let Some(size) = read_size(ring, pos, state.used - off) else {
                scan.damaged = true;
                break;
            };
            off += size;
            seen += 1;
            continue;
        }
        // A header that cannot be read ends a batch that has records, and is damage in one
        // that has none.
        if read_size(ring, pos, state.used - off).is_none() {
            scan.damaged = scan.records == 0;
            break;
        }
        let head = read_head(ring, pos);
        let first_boot = scan.first.map(|(first, _)| first.boot);
        if first_boot.is_some_and(|boot| boot != head.boot)
            || scan.encoded + head.encoded() > budget
        {
            break;
        }
        let sound = read_rec(ring, pos, state.used - off).filter(|rec| rec.seq == first + seen);
        let Some(rec) = sound else {
            scan.damaged = true;
            break;
        };
        scan.first.get_or_insert((rec, pos));
        scan.records += 1;
        scan.last = rec.seq;
        scan.encoded += rec.encoded();
        off += rec.size();
        seen += 1;
    }
    scan
}

/// Records for a reader: all of one boot, in order, with consecutive numbers. It borrows the
/// store, so it is read before the store is written again.
pub struct Batch<'a> {
    ring: &'a [u8],
    start: u32,
    records: u32,
    encoded: usize,
    boot: u32,
    first: u32,
    lost: u32,
    next: u32,
    restarted: bool,
    store: u32,
}

impl<'a> Batch<'a> {
    pub(crate) fn new(ring: &'a [u8], scan: Scan, from: u32, restarted: bool, store: u32) -> Self {
        let Some((rec, start)) = scan.first else {
            return Self {
                ring,
                start: 0,
                records: 0,
                encoded: 0,
                boot: 0,
                first: from,
                lost: 0,
                next: from,
                restarted,
                store,
            };
        };
        Self {
            ring,
            start,
            records: scan.records,
            encoded: scan.encoded,
            boot: rec.boot,
            first: rec.seq,
            lost: rec.seq - from,
            next: scan.last + 1,
            restarted,
            store,
        }
    }

    /// Whether the batch holds no record.
    pub fn is_empty(&self) -> bool {
        self.records == 0
    }

    /// How many records the batch holds.
    pub fn len(&self) -> u32 {
        self.records
    }

    /// The id of the store the batch comes from. Numbers are only comparable within one id.
    pub fn store(&self) -> u32 {
        self.store
    }

    /// The boot all of the batch's records are from. Meaningless if the batch is empty.
    pub fn boot(&self) -> u32 {
        self.boot
    }

    /// The number of the first record. If the batch is empty, the number it would start from:
    /// the higher of the number asked from and the acknowledged mark, or the mark alone for a
    /// restarted batch (see [`Batch::restarted`]) or a reader that gave no store id.
    pub fn first(&self) -> u32 {
        self.first
    }

    /// Whether the reader named a store id other than this store's, which means the store was
    /// started afresh and numbers began again. The batch then starts from the oldest record
    /// held, and the reader should tell whoever it reports to.
    pub fn restarted(&self) -> bool {
        self.restarted
    }

    /// How many numbers from the first record back to the start have no record, because the
    /// store dropped them. The start is the number asked for or the acknowledged mark,
    /// whichever is higher, so a batch asked from below the mark counts from the mark.
    pub fn lost(&self) -> u32 {
        self.lost
    }

    /// The number after the last record: what to ask for next, and to acknowledge once the
    /// batch is kept. If the batch is empty, the same as [`Batch::first`].
    pub fn next(&self) -> u32 {
        self.next
    }

    /// The bytes [`Batch::encode_into`] writes.
    pub fn encoded_len(&self) -> usize {
        self.encoded
    }

    /// The records, in order.
    pub fn lines(&self) -> Lines<'a> {
        Lines {
            ring: self.ring,
            pos: self.start,
            left: self.records,
        }
    }

    /// Writes the records to `out`, each as its level, its text length in one byte, and its
    /// text, and returns how many bytes that took. Returns `None`, writing nothing, if `out`
    /// is shorter than [`Batch::encoded_len`].
    pub fn encode_into(&self, out: &mut [u8]) -> Option<usize> {
        if out.len() < self.encoded {
            return None;
        }
        let mut at = 0;
        for line in self.lines() {
            let (a, b) = line.text();
            out[at] = line.level();
            out[at + 1] = (a.len() + b.len()) as u8;
            out[at + 2..at + 2 + a.len()].copy_from_slice(a);
            out[at + 2 + a.len()..at + 2 + a.len() + b.len()].copy_from_slice(b);
            at += 2 + a.len() + b.len();
        }
        Some(at)
    }
}

/// The records of a [`Batch`].
pub struct Lines<'a> {
    ring: &'a [u8],
    pos: u32,
    left: u32,
}

impl<'a> Iterator for Lines<'a> {
    type Item = Line<'a>;

    fn next(&mut self) -> Option<Line<'a>> {
        if self.left == 0 {
            return None;
        }
        self.left -= 1;
        // The batch's records passed their check when the batch was made.
        let rec = read_head(self.ring, self.pos);
        let text = text_parts(self.ring, self.pos, &rec);
        self.pos = (self.pos + rec.size()) % self.ring.len() as u32;
        Some(Line { rec, text })
    }
}

/// One record of a batch.
pub struct Line<'a> {
    rec: Rec,
    text: (&'a [u8], &'a [u8]),
}

impl Line<'_> {
    /// The record's number.
    pub fn seq(&self) -> u32 {
        self.rec.seq
    }

    /// The level the record was pushed with.
    pub fn level(&self) -> u8 {
        self.rec.level
    }

    /// The record's text, as the one or two slices it is stored in; the second is empty
    /// unless the text wraps the end of the ring. It is UTF-8 when the two are joined.
    pub fn text(&self) -> (&[u8], &[u8]) {
        self.text
    }
}

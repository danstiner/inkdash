//! The index as a sector holds it: format, sequence, an entry for each slot and a CRC-32 over
//! those.

use crate::{FORMAT, SECTOR, SLOTS};

const ENTRY: usize = 24;
pub(crate) const LEN: usize = 8 + SLOTS * ENTRY + 4;
const _: () = assert!(LEN <= SECTOR);

/// What a slot holds. An empty slot has a `last_read` of 0; one that holds a message, more.
#[derive(Clone, Copy, Default)]
pub(crate) struct Entry {
    pub key: u64,
    pub etag: u32,
    pub len: u32,
    /// The body's CRC-32.
    pub crc: u32,
    /// The cache's count of reads when it was last read or written.
    pub last_read: u32,
}

pub(crate) fn encode(sequence: u32, entries: &[Entry; SLOTS]) -> [u8; LEN] {
    let mut b = [0; LEN];
    b[0..4].copy_from_slice(&FORMAT.to_le_bytes());
    b[4..8].copy_from_slice(&sequence.to_le_bytes());
    for (e, b) in entries.iter().zip(b[8..].as_chunks_mut::<ENTRY>().0) {
        b[0..8].copy_from_slice(&e.key.to_le_bytes());
        for (i, field) in [e.etag, e.len, e.crc, e.last_read].into_iter().enumerate() {
            b[8 + 4 * i..][..4].copy_from_slice(&field.to_le_bytes());
        }
    }
    let crc = crc32fast::hash(&b[..LEN - 4]);
    b[LEN - 4..].copy_from_slice(&crc.to_le_bytes());
    b
}

/// The sequence and entries, or `None` for erased bytes, another format or a failed checksum.
pub(crate) fn decode(b: &[u8; LEN]) -> Option<(u32, [Entry; SLOTS])> {
    let u32_at = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    if u32_at(0) != FORMAT || crc32fast::hash(&b[..LEN - 4]) != u32_at(LEN - 4) {
        return None;
    }
    let mut entries = [Entry::default(); SLOTS];
    for (slot, e) in entries.iter_mut().enumerate() {
        let at = 8 + slot * ENTRY;
        *e = Entry {
            key: u64::from_le_bytes(b[at..at + 8].try_into().unwrap()),
            etag: u32_at(at + 8),
            len: u32_at(at + 12),
            crc: u32_at(at + 16),
            last_read: u32_at(at + 20),
        };
    }
    Some((u32_at(4), entries))
}

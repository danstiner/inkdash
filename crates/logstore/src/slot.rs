//! The two header slots at the start of the slice, and the state each holds.

use crate::ring::{crc, get_u32, put_u32};

/// The bytes of one header slot.
pub(crate) const SLOT_LEN: usize = 60;

/// Where the ring starts: after the two header slots.
pub(crate) const RING_START: usize = 2 * SLOT_LEN;

const MAGIC: [u8; 4] = *b"iLog";

/// The layout version. A slot of another version is not read.
const VERSION: u16 = 2;

/// What a store knows about itself, as kept in a header slot.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct State {
    /// Rises by one with each write of a slot; the slot with the higher one is the newer.
    pub generation: u32,
    pub boot: u32,
    /// Where the oldest record starts, in the ring.
    pub head: u32,
    /// How many bytes of the ring the records fill.
    pub used: u32,
    /// How many records are held.
    pub count: u32,
    /// The number the next record gets.
    pub next: u32,
    pub lost: u32,
    /// The reader's acknowledged mark: every number below it was delivered or is gone.
    pub acked: u32,
    /// The id the store was given when it was started.
    pub id: u32,
    /// The number of the oldest record held; `next` if none is held.
    pub oldest: u32,
    /// The numbers from `gap_from` up to, not including, `gap_to` are missing from the held
    /// ones, cut off by a damaged record. The records held are numbered `oldest` up to
    /// `gap_from` and `gap_to` up to `next`, so a gap is the only break in the numbers. With
    /// no gap both are `oldest`.
    pub gap_from: u32,
    pub gap_to: u32,
}

impl State {
    /// The state of a store that has just been started.
    pub fn fresh(id: u32) -> Self {
        Self {
            boot: 1,
            id,
            ..Self::default()
        }
    }

    /// The slot as bytes: the magic, the version, the ring size, the fields, then a check
    /// over all of those.
    pub fn encode(&self, cap: u32) -> [u8; SLOT_LEN] {
        let mut b = [0; SLOT_LEN];
        b[0..4].copy_from_slice(&MAGIC);
        b[4..6].copy_from_slice(&VERSION.to_le_bytes());
        for (i, v) in [
            cap,
            self.generation,
            self.boot,
            self.head,
            self.used,
            self.count,
            self.next,
            self.lost,
            self.acked,
            self.id,
            self.oldest,
            self.gap_from,
            self.gap_to,
        ]
        .into_iter()
        .enumerate()
        {
            put_u32(&mut b, 6 + 4 * i, v);
        }
        let check = crc(0xFFFF, &b[..SLOT_LEN - 2]);
        b[SLOT_LEN - 2..].copy_from_slice(&check.to_le_bytes());
        b
    }

    /// The state in a slot, or `None` if the slot is not one this build wrote for a ring of
    /// `cap` bytes, or fails its check.
    pub fn decode(b: &[u8], cap: u32) -> Option<Self> {
        if b[0..4] != MAGIC || b[4..6] != VERSION.to_le_bytes() {
            return None;
        }
        if crc(0xFFFF, &b[..SLOT_LEN - 2]).to_le_bytes() != b[SLOT_LEN - 2..] {
            return None;
        }
        let f = |i: usize| get_u32(b, 6 + 4 * i);
        let state = Self {
            generation: f(1),
            boot: f(2),
            head: f(3),
            used: f(4),
            count: f(5),
            next: f(6),
            lost: f(7),
            acked: f(8),
            id: f(9),
            oldest: f(10),
            gap_from: f(11),
            gap_to: f(12),
        };
        let sound = f(0) == cap
            && state.head < cap
            && state.used <= cap
            && state.acked <= state.next
            && state.oldest <= state.gap_from
            && state.gap_from <= state.gap_to
            && state.gap_to <= state.next
            && state.count == state.held_below(state.next);
        sound.then_some(state)
    }

    /// How many of the records held are numbered below `mark`.
    pub fn held_below(&self, mark: u32) -> u32 {
        let first = mark.clamp(self.oldest, self.gap_from) - self.oldest;
        let second = mark.clamp(self.gap_to, self.next) - self.gap_to;
        first + second
    }

    /// Notes that the oldest record, numbered `seq`, is no longer held.
    pub fn freed_front(&mut self, seq: u32) {
        self.oldest = seq + 1;
        if self.oldest >= self.gap_from {
            self.oldest = self.oldest.max(self.gap_to);
            self.gap_from = self.oldest;
            self.gap_to = self.oldest;
        }
    }

    /// Notes that only the first `seen` of the `count` records held are kept, the others cut
    /// off the end. A second gap cannot be told, so if the cut falls after an existing gap,
    /// every record is dropped.
    pub fn cut_back(&mut self, seen: u32) -> u32 {
        let in_run_after_gap = self.gap_from != self.gap_to && seen > self.gap_from - self.oldest;
        let seen = if in_run_after_gap { 0 } else { seen };
        let dropped = self.count - seen;
        if seen == 0 {
            self.oldest = self.next;
            self.gap_from = self.next;
            self.gap_to = self.next;
        } else if dropped > 0 {
            self.gap_from = self.oldest + seen;
            self.gap_to = self.next;
        }
        seen
    }
}

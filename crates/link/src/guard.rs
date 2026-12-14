//! The crash guard for a locale pack.
//!
//! A pack that hashes right can still crash the font code that reads it, and a crash is a reset:
//! without a guard the device would load the pack again and crash again for ever. So the device
//! stores the pack's id in RTC memory before it hands the pack's fonts to the font code, and
//! clears it after the first frame. A boot that finds the record for the pack in the partition
//! draws with the built-in font instead and reports `guard`, and keeps doing so, restart after
//! restart, until the partition holds another pack: writing one clears the record.
//!
//! RTC memory survives a restart and a crash, not a power cycle, and is not zeroed at power-on.
//! A record counts only after a [`Reset::Warm`]; a cold start, such as a power-on or a flash over
//! USB, loads the pack and sets the guard afresh. A record is five words, the magic last to be
//! written and first to be cleared, so a crash while it is written leaves no record.

use protocol::Id;

/// How the chip came up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reset {
    /// A power-on, a pin, a brown-out or a reset by USB: RTC memory holds whatever it held.
    Cold,
    /// A restart by software, a panic, a watchdog or a wake from deep sleep: RTC memory is as
    /// the last run left it.
    Warm,
}

/// The record's words: the magic, then the id as four little-endian words.
pub const WORDS: usize = 5;

/// What the first word holds while a record is there.
pub const MAGIC: u32 = 0x6C6F_6347;

/// The record for the pack `id`.
pub fn record(id: Id) -> [u32; WORDS] {
    let mut words = [MAGIC, 0, 0, 0, 0];
    let (parts, _) = id.as_bytes().as_chunks::<4>();
    for (word, part) in words[1..].iter_mut().zip(parts) {
        *word = u32::from_le_bytes(*part);
    }
    words
}

/// The id a record holds, if one is there.
pub fn recorded(words: [u32; WORDS]) -> Option<Id> {
    if words[0] != MAGIC {
        return None;
    }
    let mut bytes = [0; 16];
    let (parts, _) = bytes.as_chunks_mut::<4>();
    for (part, word) in parts.iter_mut().zip(&words[1..]) {
        *part = word.to_le_bytes();
    }
    Some(Id::new(bytes))
}

/// Whether the pack `held`, which the partition holds, is to be left alone because it was being
/// loaded when the device last went down.
pub fn guarded(words: [u32; WORDS], held: Id, reset: Reset) -> bool {
    reset == Reset::Warm && recorded(words) == Some(held)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Id = Id::new([1; 16]);
    const B: Id = Id::new([2; 16]);
    const NONE: [u32; WORDS] = [0; WORDS];

    #[test]
    fn a_record_holds_the_id_it_was_made_for() {
        let id = Id::new(*b"0123456789abcdef");
        assert_eq!(recorded(record(id)), Some(id));
        assert_eq!(recorded(NONE), None);
        // Without the magic, whatever else is in the words is no record.
        let mut torn = record(A);
        torn[0] = 0;
        assert_eq!(recorded(torn), None);
    }

    #[test]
    fn the_guard_as_a_table() {
        use Reset::{Cold, Warm};
        // (record, the pack held, how the chip came up, guarded?)
        let cases = [
            (record(A), A, Warm, true),
            // Another pack's record: that pack was replaced, or never crashed.
            (record(B), A, Warm, false),
            (NONE, A, Warm, false),
            // A cold start tries the pack again, whatever RTC memory holds.
            (record(A), A, Cold, false),
            (record(B), A, Cold, false),
            (NONE, A, Cold, false),
        ];
        for (words, held, reset, want) in cases {
            assert_eq!(
                guarded(words, held, reset),
                want,
                "{words:x?} {held} {reset:?}"
            );
        }
    }
}

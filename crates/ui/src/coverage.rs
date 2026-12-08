//! Which code points the fonts have, from a table build.rs made from the patched files.

/// One entry per run of code points of a kind, `start << 2 | kind`, in order from U+0000:
/// kind 0 no font has it, 1 a text font has it, 2 only the emoji font has it.
static RUNS: &[u32] = include!(concat!(env!("OUT_DIR"), "/coverage.in"));

const NONE: u32 = 0;
const TEXT: u32 = 1;
const EMOJI: u32 = 2;

/// Bit `c` is set when a text font has the ASCII character `c`.
const ASCII: u128 = ascii();

const fn ascii() -> u128 {
    let (mut mask, mut i) = (0u128, 0);
    while i + 1 < RUNS.len() && RUNS[i] >> 2 < 128 {
        let end = if RUNS[i + 1] >> 2 < 128 {
            RUNS[i + 1] >> 2
        } else {
            128
        };
        if RUNS[i] & 3 == TEXT {
            let mut c = RUNS[i] >> 2;
            while c < end {
                mask |= 1 << c;
                c += 1;
            }
        }
        i += 1;
    }
    mask
}

#[cfg(test)]
thread_local!(static SEARCHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

/// The kind of `c`'s run.
fn kind(c: char) -> u32 {
    let c = c as u32;
    if c < 128 {
        return if ASCII >> c & 1 == 1 { TEXT } else { NONE };
    }
    #[cfg(test)]
    SEARCHES.with(|n| n.set(n.get() + 1));
    // The last run starting at or before c; RUNS starts at 0, so there is one.
    let at = RUNS.partition_point(|&run| run >> 2 <= c);
    RUNS[at - 1] & 3
}

/// Whether any font has a glyph for `c`.
pub fn covers(c: char) -> bool {
    kind(c) != NONE
}

/// Whether only the emoji font has a glyph for `c`.
pub fn is_emoji(c: char) -> bool {
    kind(c) == EMOJI
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fonts::{EMOJI as EMOJI_FAMILY, FILES};

    /// The answers from the fonts' own character maps.
    fn reference(c: char) -> (bool, bool) {
        let owners: Vec<&str> = FILES
            .iter()
            .filter(|f| f.covers(c))
            .map(|f| f.family)
            .collect();
        let emoji = !owners.is_empty() && owners.iter().all(|&f| f == EMOJI_FAMILY);
        (!owners.is_empty(), emoji)
    }

    #[test]
    fn the_table_agrees_with_the_fonts_everywhere() {
        // Fontique reads the cmap's closing U+FFFF segment as a mapping; no font has the glyph.
        for c in (0..0xffff)
            .chain(0x10000..=0x10ffff)
            .filter_map(char::from_u32)
        {
            assert_eq!((covers(c), is_emoji(c)), reference(c), "U+{:04X}", c as u32);
        }
    }

    #[test]
    fn the_noncharacter_ffff_is_not_covered() {
        assert!(!covers('\u{ffff}') && !is_emoji('\u{ffff}'));
    }

    #[test]
    fn ascii_never_reaches_the_search() {
        let before = SEARCHES.with(|n| n.get());
        for c in (0..128u8).map(char::from) {
            covers(c);
            is_emoji(c);
        }
        assert_eq!(SEARCHES.with(|n| n.get()), before);
        covers('\u{e9}');
        assert_eq!(SEARCHES.with(|n| n.get()), before + 1);
    }
}

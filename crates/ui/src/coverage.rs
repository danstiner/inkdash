//! Which code points the fonts have, from a table build.rs made from the patched files.

const NONE: u8 = 0;
const EMOJI: u8 = 2;

/// 128 code points at 2 bits each: 0 no font has it, 1 a text font has it, 2 only the emoji
/// font has it. One 32-byte cache line.
#[repr(align(32))]
struct Block([u8; 32]);

// INDEX (a block for each page of 128 code points, up to the last one a font has) and BLOCKS,
// written by build.rs.
include!(concat!(env!("OUT_DIR"), "/coverage.in"));

/// The kind of `c`.
fn kind(c: char) -> u8 {
    let c = c as u32;
    let Some(&block) = INDEX.get((c >> 7) as usize) else {
        return NONE;
    };
    (BLOCKS[block as usize].0[((c >> 2) & 31) as usize] >> ((c & 3) * 2)) & 3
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

    /// The first code point past the index: none of those is in a font.
    const TOP: u32 = INDEX.len() as u32 * 128;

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
    fn blocks_are_unique_and_nothing_past_the_top_is_covered() {
        for (i, a) in BLOCKS.iter().enumerate() {
            assert!(BLOCKS[..i].iter().all(|b| b.0 != a.0), "block {i} repeats");
        }
        assert_eq!(std::mem::align_of::<Block>(), 32);
        assert_eq!(std::mem::size_of::<Block>(), 32);
        let past = (TOP..=char::MAX as u32).filter_map(char::from_u32);
        assert!(past.into_iter().all(|c| !covers(c) && !is_emoji(c)));
    }
}

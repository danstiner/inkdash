//! Which characters of a source font a merge copies in.

use std::ops::RangeInclusive;

use icu_properties::CodePointMapData;
use icu_properties::props::GeneralCategory;
use skrifa::{FontRef, MetadataProvider};

use crate::Error;

/// Whether a merge leaves `c` out, by its Unicode category: spaces (the shaper draws those at
/// their standard widths), combining marks, format characters such as the soft hyphen, and
/// controls.
pub fn excluded(c: char) -> bool {
    use GeneralCategory::*;
    matches!(
        CodePointMapData::<GeneralCategory>::new().get(c),
        SpaceSeparator
            | LineSeparator
            | ParagraphSeparator
            | NonspacingMark
            | EnclosingMark
            | Format
            | Control
    )
}

/// Every character `font` maps, in code point order.
pub fn chars(font: &[u8]) -> Result<Vec<char>, Error> {
    let font = FontRef::new(font).map_err(|e| Error::Read(e.to_string()))?;
    let map = font.charmap();
    Ok((0..=0x10ffff)
        .filter_map(char::from_u32)
        .filter(|&c| map.map(c).is_some())
        .collect())
}

/// The characters in `ranges` that `source` maps and `own` doesn't, minus `excluded` ones, in
/// code point order.
pub fn lacking(
    own: &[u8],
    source: &[u8],
    ranges: &[RangeInclusive<char>],
) -> Result<Vec<char>, Error> {
    let read = |data| FontRef::new(data).map_err(|e| Error::Read(e.to_string()));
    let (own, source) = (read(own)?, read(source)?);
    let (own, source) = (own.charmap(), source.charmap());
    Ok(ranges
        .iter()
        .flat_map(|r| r.clone())
        .filter(|&c| source.map(c).is_some() && own.map(c).is_none() && !excluded(c))
        .collect())
}

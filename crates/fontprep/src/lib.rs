//! Patches TrueType fonts at build time. The font files in the repo stay as they are.
//!
//! `patch` applies the ready-made edits. Other edits build a `Plan` directly: it gathers new
//! glyphs and metric changes, and `Plan::finish` rewrites every table that must agree.

mod compose;
mod copy;
mod emoji;
mod kern;
mod merge;
mod plan;

use std::fmt;

pub use emoji::{STARS, emoji_font, emoji_set};
pub use merge::{chars, excluded, lacking};
pub use plan::{NewGlyph, Plan};

/// What to change in one font.
#[derive(Clone, Debug, Default)]
pub struct Edits<'a> {
    /// New advances in thousandths of an em, keeping each glyph's left side bearing.
    pub advances: Vec<(char, u16)>,
    /// Characters to copy in from other fonts.
    pub copies: Vec<GlyphCopy<'a>>,
    /// Kerning added to the font as a `kern` feature: (left characters, right characters, value
    /// in thousandths of an em), each pair of one left and one right character.
    pub kerning: &'a [(&'a str, &'a str, i16)],
    /// Accented letters to build from our base letter and a source's mark where that can be
    /// done (`Plan::compose_glyphs`), and to copy whole where it can't.
    pub composes: Vec<GlyphCopy<'a>>,
}

/// Characters to copy from another font, at one point in its variation space. Each becomes a
/// new glyph, scaled so the source's cap height equals the target's, and the character maps
/// to it. The target's own glyph for it stays in the font.
#[derive(Clone, Debug)]
pub struct GlyphCopy<'a> {
    /// The source font's file.
    pub font: &'a [u8],
    /// Axis values, such as `("wght", 413.0)`; an axis not named stays at its default.
    pub location: &'a [(&'a str, f32)],
    pub chars: &'a [char],
}

#[derive(Debug)]
pub enum Error {
    /// The font can't be read, or a table is missing.
    Read(String),
    /// The font has something this patcher would lose or break.
    Unsupported(String),
    /// An edit names a character the font doesn't have.
    Missing(char),
    /// A number doesn't fit where the font format keeps it.
    TooBig(&'static str),
    /// A table can't be written.
    Write(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Read(e) => write!(f, "can't read the font: {e}"),
            Error::Unsupported(what) => write!(f, "unsupported: {what}"),
            Error::Missing(c) => write!(f, "the font has no glyph for U+{:04X}", *c as u32),
            Error::TooBig(what) => write!(f, "{what} doesn't fit the font format"),
            Error::Write(e) => write!(f, "can't write the font: {e}"),
        }
    }
}

impl std::error::Error for Error {}

/// The font with `edits` applied; the same input gives the same bytes. With nothing to
/// change, the input comes back as it is.
///
/// Every outline, side bearing, character mapping and layout table is kept. Fonts with
/// cmap subtables other than Unicode ones are refused.
pub fn patch(font: &[u8], edits: &Edits<'_>) -> Result<Vec<u8>, Error> {
    let mut plan = Plan::new(font)?;
    for &(c, thousandths) in &edits.advances {
        plan.set_advance(c, thousandths)?;
    }
    for copy in &edits.copies {
        plan.copy_glyphs(copy)?;
    }
    for compose in &edits.composes {
        plan.compose_glyphs(compose)?;
    }
    plan.add_kerning(edits.kerning)?;
    plan.finish()
}

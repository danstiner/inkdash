//! Patches TrueType fonts at build time. The font files in the repo stay as they are.
//!
//! `patch` applies the ready-made edits. Other edits build a `Plan` directly: it gathers new
//! glyphs and metric changes, and `Plan::finish` rewrites every table that must agree.

mod plan;

use std::fmt;

pub use plan::{NewGlyph, Plan};

/// What to change in one font.
#[derive(Clone, Debug, Default)]
pub struct Edits {
    /// New advances in thousandths of an em, keeping each glyph's left side bearing.
    pub advances: Vec<(char, u16)>,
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
pub fn patch(font: &[u8], edits: &Edits) -> Result<Vec<u8>, Error> {
    let mut plan = Plan::new(font)?;
    for &(c, thousandths) in &edits.advances {
        plan.set_advance(c, thousandths)?;
    }
    plan.finish()
}

//! Patches TrueType fonts at build time. The font files in the repo stay as they are.

use std::collections::BTreeMap;
use std::fmt;

use read_fonts::types::{FWord, GlyphId, UfWord};
use read_fonts::{FontRef, TableProvider};
use write_fonts::FontBuilder;
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::tables::hhea::Hhea;
use write_fonts::tables::hmtx::{Hmtx, LongMetric};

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
            Error::Missing(c) => write!(f, "the font has no glyph for U+{:04X}", *c as u32),
            Error::TooBig(what) => write!(f, "{what} doesn't fit the font format"),
            Error::Write(e) => write!(f, "can't write the font: {e}"),
        }
    }
}

impl std::error::Error for Error {}

fn read<T>(r: Result<T, read_fonts::ReadError>) -> Result<T, Error> {
    r.map_err(|e| Error::Read(e.to_string()))
}

fn fit<T: TryFrom<i64>>(n: i64, what: &'static str) -> Result<T, Error> {
    T::try_from(n).map_err(|_| Error::TooBig(what))
}

/// The font with `edits` applied; the same input gives the same bytes. With nothing to
/// change, the input comes back as it is.
///
/// Only hmtx and hhea are rewritten: every outline, side bearing, mapping and layout table
/// is kept, and hhea's aggregates are recomputed from the final metrics and outlines.
pub fn patch(font: &[u8], edits: &Edits) -> Result<Vec<u8>, Error> {
    if edits.advances.is_empty() {
        return Ok(font.to_vec());
    }
    let font = read(FontRef::new(font))?;
    let upem = i64::from(read(font.head())?.units_per_em());
    let count = u32::from(read(font.maxp())?.num_glyphs());
    let hmtx = read(font.hmtx())?;
    let mut metrics: Vec<(u16, i16)> = (0..count)
        .map(|g| {
            let g = GlyphId::new(g);
            (
                hmtx.advance(g).unwrap_or(0),
                hmtx.side_bearing(g).unwrap_or(0),
            )
        })
        .collect();

    let cmap = read(font.cmap())?;
    let mut set: BTreeMap<GlyphId, u16> = BTreeMap::new();
    for &(c, thousandths) in &edits.advances {
        let g = cmap.map_codepoint(c).ok_or(Error::Missing(c))?;
        let units = (i64::from(thousandths) * upem + 500) / 1000;
        set.insert(g, fit(units, "an advance")?);
    }
    for (g, advance) in set {
        metrics[g.to_u32() as usize].0 = advance;
    }

    // (left side bearing, right side bearing, extent) of each glyph with an outline.
    let loca = read(font.loca(read(font.head())?.index_to_loc_format() == 1))?;
    let glyf = read(font.glyf())?;
    let mut inked = Vec::new();
    for (g, &(advance, lsb)) in metrics.iter().enumerate() {
        let at = loca.get(GlyphId::new(g as u32), &glyf);
        if let Some(glyph) = at.and_then(|l| l.into_glyph()) {
            let extent = i64::from(lsb) + i64::from(glyph.x_max()) - i64::from(glyph.x_min());
            inked.push((i64::from(lsb), i64::from(advance) - extent, extent));
        }
    }

    let mut hhea: Hhea = read(font.hhea())?.to_owned_table();
    hhea.number_of_h_metrics = fit(i64::from(count), "the glyph count")?;
    hhea.advance_width_max = UfWord::new(metrics.iter().map(|m| m.0).max().unwrap_or(0));
    if !inked.is_empty() {
        let low = |pick: fn(&(i64, i64, i64)) -> i64| inked.iter().map(pick).min().unwrap();
        let extent = inked.iter().map(|i| i.2).max().unwrap();
        hhea.min_left_side_bearing = FWord::new(fit(low(|i| i.0), "a left side bearing")?);
        hhea.min_right_side_bearing = FWord::new(fit(low(|i| i.1), "a right side bearing")?);
        hhea.x_max_extent = FWord::new(fit(extent, "the extent")?);
    }
    let long = metrics
        .iter()
        .map(|&(a, b)| LongMetric::new(a, b))
        .collect();

    let built = |e: write_fonts::BuilderError| Error::Write(e.to_string());
    let mut out = FontBuilder::new();
    out.add_table(&hhea).map_err(built)?;
    out.add_table(&Hmtx::new(long, Vec::new())).map_err(built)?;
    out.copy_missing_tables(font);
    Ok(out.build())
}

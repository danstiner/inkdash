//! Glyphs copied from another font: drawn at a variation location, scaled to the target's cap
//! height, and added to a `Plan` as new glyphs.

use kurbo::{BezPath, PathEl, Point, Shape};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider};
use write_fonts::dump_table;
use write_fonts::tables::glyf::SimpleGlyph;

use crate::plan::fit;
use crate::{Error, GlyphCopy, NewGlyph, Plan};

/// Collects an outline as a path. A cubic curve is an error: `glyf` has only quadratics.
#[derive(Default)]
struct Pen {
    path: BezPath,
    cubic: bool,
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to((x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to((x, y));
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.path.quad_to((cx0, cy0), (x, y));
    }
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
        self.cubic = true;
    }
    fn close(&mut self) {
        self.path.close_path();
    }
}

pub(crate) fn read<T, E: std::fmt::Display>(r: Result<T, E>) -> Result<T, Error> {
    r.map_err(|e| Error::Read(e.to_string()))
}

/// The outline of `c` in font units at `location`, and its advance.
pub(crate) fn draw(
    font: &FontRef,
    location: LocationRef,
    c: char,
) -> Result<(BezPath, f32), Error> {
    let glyph = font.charmap().map(c).ok_or(Error::Missing(c))?;
    let outline = font
        .outline_glyphs()
        .get(glyph)
        .ok_or(Error::Read(format!("no outline for {c:?}")))?;
    let mut pen = Pen::default();
    read(outline.draw(DrawSettings::unhinted(Size::unscaled(), location), &mut pen))?;
    if pen.cubic {
        return Err(Error::Unsupported(format!(
            "{c:?} has cubic curves; glyf takes only quadratic ones"
        )));
    }
    let advance = font
        .glyph_metrics(Size::unscaled(), location)
        .advance_width(glyph)
        .ok_or(Error::Read(format!("no advance for {c:?}")))?;
    Ok((pen.path, advance))
}

pub(crate) fn cap_height(font: &FontRef, location: LocationRef) -> Result<f64, Error> {
    let (path, _) = draw(font, location, 'H')?;
    Ok(path.bounding_box().max_y())
}

/// The path with every point scaled and rounded to whole font units.
pub(crate) fn scaled(path: &BezPath, scale: f64) -> BezPath {
    let r = |p: Point| Point::new((p.x * scale).round(), (p.y * scale).round());
    BezPath::from_vec(
        path.elements()
            .iter()
            .map(|el| match *el {
                PathEl::MoveTo(p) => PathEl::MoveTo(r(p)),
                PathEl::LineTo(p) => PathEl::LineTo(r(p)),
                PathEl::QuadTo(a, b) => PathEl::QuadTo(r(a), r(b)),
                PathEl::CurveTo(a, b, c) => PathEl::CurveTo(r(a), r(b), r(c)),
                PathEl::ClosePath => PathEl::ClosePath,
            })
            .collect(),
    )
}

/// The `glyf` bytes of a path, and its left side bearing; an empty path has neither.
pub(crate) fn outline_of(path: &BezPath, c: char) -> Result<(Option<Vec<u8>>, i16), Error> {
    if path.elements().is_empty() {
        return Ok((None, 0));
    }
    let glyph =
        SimpleGlyph::from_bezpath(path).map_err(|e| Error::Write(format!("{c:?}: {e:?}")))?;
    let bytes = dump_table(&glyph).map_err(|e| Error::Write(e.to_string()))?;
    Ok((Some(bytes), glyph.bbox.x_min))
}

/// The source font at one point of its variation space, and the scale to our cap height.
pub(crate) struct Source<'a> {
    pub font: FontRef<'a>,
    location: skrifa::instance::Location,
    pub scale: f64,
}

impl Source<'_> {
    pub fn at(&self) -> LocationRef<'_> {
        LocationRef::from(&self.location)
    }
}

impl Plan<'_> {
    /// The source `copy` names, opened, with the scale that matches its cap height to ours.
    pub(crate) fn open<'a>(&self, copy: &GlyphCopy<'a>) -> Result<Source<'a>, Error> {
        let font = read(FontRef::new(copy.font))?;
        let location = font.axes().location(copy.location.iter().copied());
        let scale = cap_height(self.font(), LocationRef::default())?
            / cap_height(&font, LocationRef::from(&location))?;
        Ok(Source {
            font,
            location,
            scale,
        })
    }

    /// Adds the characters of `copy` as new glyphs, each scaled by the ratio of the two fonts'
    /// cap heights, and maps them to those. The font's own glyphs for them stay.
    pub fn copy_glyphs(&mut self, copy: &GlyphCopy) -> Result<(), Error> {
        let source = self.open(copy)?;
        self.copy_chars(&source, copy.chars)
    }

    pub(crate) fn copy_chars(&mut self, source: &Source, chars: &[char]) -> Result<(), Error> {
        for &c in chars {
            let (path, advance) = draw(&source.font, source.at(), c)?;
            // Whole units in the target's em; side bearings scale with the outline.
            let (outline, lsb) = outline_of(&scaled(&path, source.scale), c)?;
            self.add(NewGlyph {
                advance: fit((advance as f64 * source.scale).round() as i64, "an advance")?,
                lsb,
                outline,
                codes: vec![c],
            });
        }
        Ok(())
    }
}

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

fn read<T, E: std::fmt::Display>(r: Result<T, E>) -> Result<T, Error> {
    r.map_err(|e| Error::Read(e.to_string()))
}

/// The outline of `c` in font units at `location`, and its advance.
fn draw(font: &FontRef, location: LocationRef, c: char) -> Result<(BezPath, f32), Error> {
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

fn cap_height(font: &FontRef, location: LocationRef) -> Result<f64, Error> {
    let (path, _) = draw(font, location, 'H')?;
    Ok(path.bounding_box().max_y())
}

impl Plan<'_> {
    /// Adds the characters of `copy` as new glyphs, each scaled by the ratio of the two fonts'
    /// cap heights, and maps them to those. The font's own glyphs for them stay.
    pub fn copy_glyphs(&mut self, copy: &GlyphCopy) -> Result<(), Error> {
        let source = read(FontRef::new(copy.font))?;
        let axes = source.axes();
        let location = axes.location(copy.location.iter().copied());
        let at = LocationRef::from(&location);
        let own = self.font().clone();
        let scale = cap_height(&own, LocationRef::default())? / cap_height(&source, at)?;
        for &c in copy.chars {
            let (path, advance) = draw(&source, at, c)?;
            // Whole units in the target's em; side bearings scale with the outline.
            let round = |v: f64| (v * scale).round();
            let r = |p: Point| Point::new(round(p.x), round(p.y));
            let path = BezPath::from_vec(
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
            );
            let (outline, lsb) = if path.elements().is_empty() {
                (None, 0)
            } else {
                let glyph = SimpleGlyph::from_bezpath(&path)
                    .map_err(|e| Error::Write(format!("{c:?}: {e:?}")))?;
                let lsb = glyph.bbox.x_min;
                let bytes = dump_table(&glyph).map_err(|e| Error::Write(e.to_string()))?;
                (Some(bytes), lsb)
            };
            self.add(NewGlyph {
                advance: fit(round(advance.into()) as i64, "an advance")?,
                lsb,
                outline,
                codes: vec![c],
            });
        }
        Ok(())
    }
}

//! Accented letters built from our own base letter and Source's accent, as `glyf` composites.
//!
//! Source draws each precomposed letter as its base plus a mark. The mark is what is left of
//! the precomposed outline once the base's contours are taken out. It is added once as a glyph
//! of its own, with no character, and each letter refers to our base and to that mark, placed
//! as Source places it relative to its own base: centred over the ink of the base (above or
//! below), at the gap Source leaves, or, for a mark below such as a cedilla or an ogonek, at
//! the same offset from the centre of the base as in Source. A mark above that stands beside
//! the stem (the tick of ť, ď, ľ) keeps its offset from the stem's right edge. A letter whose
//! accent Source merges into the outline, or with no base to build on, is copied whole.

use std::collections::HashMap;

use icu_normalizer::DecomposingNormalizerBorrowed;
use kurbo::{BezPath, PathEl, Point, Shape};
use read_fonts::TableProvider;
use read_fonts::types::GlyphId;
type SourceFont<'a> = skrifa::FontRef<'a>;
use skrifa::MetadataProvider;
use skrifa::instance::LocationRef;

use crate::copy::{Source, draw, outline_of, scaled};
use crate::plan::fit;
use crate::{Error, GlyphCopy, NewGlyph, Plan};

/// A band of this share of the height, at the top or bottom of the ink, finds its centre.
const EDGE: f64 = 0.08;
/// The share of a mark's height, from its lower edge, that locates a mark below.
const FOOT: f64 = 0.3;

fn contours(path: &BezPath) -> Vec<Vec<PathEl>> {
    let mut out: Vec<Vec<PathEl>> = Vec::new();
    for &el in path.elements() {
        match (el, out.last_mut()) {
            (PathEl::MoveTo(_), _) | (_, None) => out.push(vec![el]),
            (_, Some(last)) => last.push(el),
        }
    }
    out
}

/// A contour as numbers, for comparing: to 1/16 of a unit.
fn key(contour: &[PathEl]) -> Vec<i64> {
    let q = |p: &Point| [(p.x * 16.0).round() as i64, (p.y * 16.0).round() as i64];
    contour
        .iter()
        .flat_map(|el| match el {
            PathEl::MoveTo(p) => [vec![0], q(p).to_vec()].concat(),
            PathEl::LineTo(p) => [vec![1], q(p).to_vec()].concat(),
            PathEl::QuadTo(a, b) => [vec![2], q(a).to_vec(), q(b).to_vec()].concat(),
            PathEl::CurveTo(a, b, c) => {
                [vec![3], q(a).to_vec(), q(b).to_vec(), q(c).to_vec()].concat()
            }
            PathEl::ClosePath => vec![4],
        })
        .collect()
}

fn points(path: &BezPath) -> Vec<Point> {
    let mut out = Vec::new();
    kurbo::flatten(path.iter(), 0.25, |el| {
        if let PathEl::MoveTo(p) | PathEl::LineTo(p) = el {
            out.push(p);
        }
    });
    out
}

/// The x range of the points within `share` of the height from the top or bottom of `pts`.
fn edge(pts: &[Point], top: bool, share: f64) -> (f64, f64) {
    let ys = || pts.iter().map(|p| p.y);
    let (lo, hi) = (ys().fold(f64::MAX, f64::min), ys().fold(f64::MIN, f64::max));
    let band = share * (hi - lo);
    let xs: Vec<f64> = pts
        .iter()
        .filter(|p| {
            if top {
                p.y >= hi - band
            } else {
                p.y <= lo + band
            }
        })
        .map(|p| p.x)
        .collect();
    (
        xs.iter().copied().fold(f64::MAX, f64::min),
        xs.iter().copied().fold(f64::MIN, f64::max),
    )
}

/// Whether Source builds this glyph from parts. One drawn in a single piece has its mark merged
/// into the letter, and is not taken apart.
fn is_composite(font: &SourceFont, glyph: skrifa::GlyphId) -> Option<bool> {
    let head = font.head().ok()?;
    let loca = font.loca(head.index_to_loc_format() == 1).ok()?;
    let at = glyph.to_u32() as usize;
    let (start, end) = (loca.get_raw(at)?, loca.get_raw(at + 1)?);
    let bytes = font
        .glyf()
        .ok()?
        .offset_data()
        .as_bytes()
        .get(start as usize..end as usize)?;
    Some(bytes.len() >= 2 && i16::from_be_bytes([bytes[0], bytes[1]]) < 0)
}

fn middle((a, b): (f64, f64)) -> f64 {
    (a + b) / 2.0
}

fn moved(path: &BezPath, dx: f64, dy: f64) -> BezPath {
    kurbo::Affine::translate((dx, dy)) * path.clone()
}

/// Where Source puts the mark of a letter, measured on Source's glyphs.
struct Placed {
    mark: BezPath,
    /// Source's base, as a path.
    base: BezPath,
    /// Source's whole letter, when the mark is merged into it.
    merged: Option<BezPath>,
    base_char: char,
}

impl Plan<'_> {
    /// Adds the characters of `copy` as accented letters: our base letter and Source's mark
    /// (see the module docs). A character that can't be built so is copied whole instead. Gives
    /// the characters copied whole.
    pub fn compose_glyphs(&mut self, copy: &GlyphCopy) -> Result<Vec<char>, Error> {
        let source = self.open(copy)?;
        let mut marks: HashMap<Vec<i64>, GlyphId> = HashMap::new();
        let mut whole = Vec::new();
        for &c in copy.chars {
            if !self.compose_one(&source, c, &mut marks)? {
                whole.push(c);
            }
        }
        self.copy_chars(&source, &whole)?;
        Ok(whole)
    }

    fn compose_one(
        &mut self,
        source: &Source,
        c: char,
        marks: &mut HashMap<Vec<i64>, GlyphId>,
    ) -> Result<bool, Error> {
        let normaliser = DecomposingNormalizerBorrowed::new_nfd();
        let parts: Vec<char> = normaliser.normalize(&c.to_string()).chars().collect();
        let [base_char, mark_char] = parts[..] else {
            return Ok(false);
        };
        let Some(found) = self.split(source, c, base_char, mark_char)? else {
            return Ok(false);
        };
        let own = self.font().clone();
        let own_at = LocationRef::default();
        let Some(base_id) = own.charmap().map(found.base_char) else {
            return Ok(false);
        };
        let (ours, _) = draw(&own, own_at, found.base_char)?;
        let scale = source.scale;
        let (src_base, ob) = (points(&found.base), ours.bounding_box());
        let (our_pts, bb) = (points(&ours), found.base.bounding_box());
        let mb = found.mark.bounding_box();

        // Mark above or below its letter, from where Source has it; merged ones hang below.
        let above = found.merged.is_none() && mb.min_y() >= (bb.min_y() + bb.max_y()) / 2.0;
        let (src_c, our_c) = (
            middle(edge(&src_base, above, EDGE)),
            middle(edge(&our_pts, above, EDGE)),
        );

        // The mark as a glyph of its own, scaled like the copies and with its corner at 0, 0.
        let mark = scaled(&found.mark, scale);
        let m = mark.bounding_box();
        let origin = moved(&mark, -m.min_x(), -m.min_y());
        let (w, h) = (m.width(), m.height());
        let mark_pts = points(&origin);
        let foot = |pts: &[Point]| middle(edge(pts, false, FOOT));

        let (x, y);
        if above {
            let src_stem = edge(&src_base, true, EDGE).1;
            let beside = mb.center().x > src_stem;
            x = if beside {
                edge(&our_pts, true, EDGE).1 + (mb.min_x() - src_stem) * scale
            } else {
                our_c - w / 2.0
            };
            y = ob.max_y() + (mb.min_y() - bb.max_y()) * scale;
        } else {
            // Below: at Source's offset from the centre of the base (a cedilla, a comma, an
            // ogonek) at Source's gap, or, merged, at Source's depth below the base.
            let offset = match &found.merged {
                // Merged: the lowest part of the letter, as tall as a share of the ogonek, is its foot.
                Some(whole) => {
                    let pts = points(whole);
                    let low = pts.iter().map(|p| p.y).fold(f64::MAX, f64::min);
                    let foot: Vec<Point> = pts
                        .into_iter()
                        .filter(|p| p.y <= low + FOOT * mb.height())
                        .collect();
                    middle(edge(&foot, false, 1.0)) - src_c
                }
                None => foot(&points(&found.mark)) - src_c,
            };
            x = our_c + offset * scale - foot(&mark_pts);
            y = match &found.merged {
                Some(whole) => ob.min_y() + (whole.bounding_box().min_y() - bb.min_y()) * scale,
                None => ob.min_y() - (bb.min_y() - mb.max_y()) * scale - h,
            };
        }

        let glyph = match marks.get(&key(origin.elements())) {
            Some(&g) => g,
            None => {
                let (outline, lsb) = outline_of(&origin, c)?;
                let g = self.add(NewGlyph {
                    advance: 0,
                    lsb,
                    outline,
                    codes: Vec::new(),
                });
                marks.insert(key(origin.elements()), g);
                g
            }
        };
        let base = GlyphId::new(base_id.to_u32());
        let (x, y) = (
            fit(x.round() as i64, "an offset")?,
            fit(y.round() as i64, "an offset")?,
        );
        self.add_composite(vec![c], &[(base, 0, 0), (glyph, x, y)])?;
        Ok(true)
    }

    /// Source's base and mark of `c`, or None when it can't be built from ours.
    fn split(
        &self,
        source: &Source,
        c: char,
        base_char: char,
        mark_char: char,
    ) -> Result<Option<Placed>, Error> {
        let (whole, _) = draw(&source.font, source.at(), c)?;
        let built_from_parts = source
            .font
            .charmap()
            .map(c)
            .and_then(|g| is_composite(&source.font, g))
            .unwrap_or(false);
        let letters = match base_char {
            'i' => vec!['i', '\u{131}'],
            'j' => vec!['j', '\u{237}'],
            _ => vec![base_char],
        };
        for letter in letters {
            if source.font.charmap().map(letter).is_none() {
                continue;
            }
            let (base, _) = draw(&source.font, source.at(), letter)?;
            let mut left = contours(&whole);
            let matched = contours(&base).iter().all(|b| {
                left.iter()
                    .position(|w| key(w) == key(b))
                    .map(|k| left.remove(k))
                    .is_some()
            });
            if built_from_parts && matched && !left.is_empty() {
                let mark = BezPath::from_vec(left.concat());
                return Ok(Some(Placed {
                    mark,
                    base,
                    merged: None,
                    base_char: letter,
                }));
            }
            // An ogonek is merged into the letter: use Source's own ogonek, placed as in the letter.
            if mark_char == '\u{328}' && source.font.charmap().map(mark_char).is_some() {
                let (mark, _) = draw(&source.font, source.at(), mark_char)?;
                return Ok(Some(Placed {
                    mark,
                    base,
                    merged: Some(whole),
                    base_char: letter,
                }));
            }
        }
        Ok(None)
    }
}

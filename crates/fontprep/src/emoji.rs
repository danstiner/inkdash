//! The emoji font: Noto Emoji at one weight, cut to the single-code-point emoji, written as a
//! new font with the vertical metrics of a text font.

use icu_properties::CodePointSetData;
use icu_properties::props::{Emoji, EmojiComponent};
use kurbo::{BezPath, PathEl, Point, Shape};
use read_fonts::tables::glyf::Glyph;
use read_fonts::types::{FWord, NameId, Tag, UfWord, Version16Dot16};
use read_fonts::{FontData, FontRead, TableProvider};
use skrifa::instance::LocationRef;
use skrifa::{FontRef, MetadataProvider};
use write_fonts::FontBuilder;
use write_fonts::OffsetMarker;
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::tables::cmap::Cmap;
use write_fonts::tables::hmtx::{Hmtx, LongMetric};
use write_fonts::tables::name::{Name, NameRecord};
use write_fonts::tables::os2::Os2;
use write_fonts::tables::post::Post;

use crate::Error;
use crate::copy::{cap_height, draw, outline_of, read, scaled};
use crate::plan::fit;

/// The unit square the font is scaled to.
const UPEM: u16 = 1000;

/// Characters of the emoji font apart from the ones the text fonts have: © ® ™ are text.
const TEXT: [char; 3] = ['\u{a9}', '\u{ae}', '\u{2122}'];

/// A rating's stars: black, white, and one with its left half black. No font we carry has them,
/// so they are drawn here, for a rating to be written as text.
pub const STARS: [char; 3] = ['\u{2605}', '\u{2606}', '\u{2bea}'];
/// A star in units of the em's 1000: the radius of its points, its inner corners as a share of
/// that, the white star's line, and its advance. It is centred on half the cap height.
const STAR_RADIUS: f64 = 444.0;
const STAR_INNER: f64 = 0.42;
const STAR_LINE: f64 = 64.0;
const STAR_ADVANCE: f64 = 1050.0;

/// The star `kind` of [`STARS`], centred `middle` above the baseline.
fn star(kind: usize, middle: f64) -> BezPath {
    let (sin, cos) = 36f64.to_radians().sin_cos();
    // The ten corners from the top, clockwise, `share` of the way out from the centre.
    let centre = Point::new(STAR_ADVANCE / 2.0, middle - STAR_RADIUS * (1.0 - cos) / 2.0);
    let corner = |i: usize, share: f64| {
        let radius = share * STAR_RADIUS * if i.is_multiple_of(2) { 1.0 } else { STAR_INNER };
        let (s, c) = (36.0 * i as f64).to_radians().sin_cos();
        Point::new(centre.x + radius * s, centre.y + radius * c)
    };
    let mut path = BezPath::new();
    let mut ring = |corners: &mut dyn Iterator<Item = Point>| {
        path.move_to(corners.next().unwrap_or(centre));
        corners.for_each(|p| path.line_to(p));
        path.close_path();
    };
    ring(&mut (0..10).map(|i| corner(i, 1.0)));
    // The hole is the star again, smaller by the line's width at every edge, drawn the other
    // way round: all of it for the white star, its right half for the half star.
    let edge = STAR_RADIUS * STAR_INNER * sin / (STAR_INNER * sin).hypot(1.0 - STAR_INNER * cos);
    let hole = 1.0 - STAR_LINE / edge;
    match kind {
        1 => ring(&mut (0..10).rev().map(|i| corner(i, hole))),
        2 => ring(&mut (0..=5).rev().map(|i| corner(i, hole))),
        _ => {}
    }
    scaled(&path, 1.0)
}

/// The single-code-point emoji that `noto` maps and no font in `text` has: Unicode's Emoji
/// property without its components (digits, `#`, `*`, regional indicators, skin tones, hair,
/// tags). With them [`STARS`], which `noto` need not map. In code point order.
pub fn emoji_set(noto: &[u8], text: &[&[u8]]) -> Result<Vec<char>, Error> {
    let noto = read(FontRef::new(noto))?;
    let text: Vec<FontRef> = text
        .iter()
        .map(|t| read(FontRef::new(t)))
        .collect::<Result<_, _>>()?;
    let (emoji, component) = (
        CodePointSetData::new::<Emoji>(),
        CodePointSetData::new::<EmojiComponent>(),
    );
    let (noto, text): (_, Vec<_>) = (noto.charmap(), text.iter().map(|t| t.charmap()).collect());
    Ok(('\u{80}'..='\u{1ffff}')
        .filter(|&c| {
            let ours = emoji.contains(c) && !component.contains(c) && !TEXT.contains(&c);
            STARS.contains(&c) || (ours && noto.map(c).is_some())
        })
        .filter(|&c| !text.iter().any(|t| t.map(c).is_some()))
        .collect())
}

/// A static font of `chars` from `noto` at `wght`, scaled to 1000 units per em, with the
/// vertical metrics of `metrics_from`, tables glyf, loca, cmap (format 12 with the BMP in
/// format 4), hmtx, hhea, head, maxp, OS/2, name and post 3; no layout tables or hinting.
/// The same input gives the same bytes.
pub fn emoji_font(
    noto: &[u8],
    metrics_from: &[u8],
    wght: f32,
    chars: &[char],
) -> Result<Vec<u8>, Error> {
    let font = read(FontRef::new(noto))?;
    let zen = read(FontRef::new(metrics_from))?;
    let location = font.axes().location([("wght", wght)]);
    let at = LocationRef::from(&location);
    let scale = f64::from(UPEM) / f64::from(read(font.head())?.units_per_em());
    let star_middle = cap_height(&zen, LocationRef::default())?
        * (f64::from(UPEM) / f64::from(read(zen.head())?.units_per_em()))
        / 2.0;

    // Glyph 0 is empty, so a character no font has draws nothing.
    let mut glyf: Vec<u8> = Vec::new();
    let mut offsets = vec![0u32, 0];
    let mut metrics = vec![(0u16, 0i16)];
    let mut boxes: Vec<Option<[i16; 4]>> = vec![None];
    let (mut points, mut contours) = (0u16, 0u16);
    let mut map = Vec::new();
    for (k, &c) in chars.iter().enumerate() {
        let (path, advance) = match STARS.iter().position(|&s| s == c) {
            Some(kind) => (star(kind, star_middle), STAR_ADVANCE),
            None => {
                let (path, advance) = draw(&font, at, c)?;
                (implied(&scaled(&path, scale)), f64::from(advance) * scale)
            }
        };
        let (outline, lsb) = outline_of(&path, c)?;
        let mut inked = None;
        if let Some(bytes) = outline {
            if let Ok(Glyph::Simple(g)) = Glyph::read(FontData::new(&bytes)) {
                points = points.max(fit(g.num_points() as i64, "points in a glyph")?);
                contours = contours.max(fit(i64::from(g.number_of_contours()), "contours")?);
            }
            glyf.extend_from_slice(&bytes);
            glyf.resize(glyf.len().next_multiple_of(4), 0);
            let b = path.bounding_box();
            inked = Some([b.x0, b.y0, b.x1, b.y1].map(|v| v as i16));
        }
        boxes.push(inked);
        offsets.push(fit(glyf.len() as i64, "glyf")?);
        metrics.push((fit(advance.round() as i64, "an advance")?, lsb));
        map.push((c, read_fonts::types::GlyphId::new(k as u32 + 1)));
    }
    let total: u16 = fit(metrics.len() as i64, "the glyph count")?;
    let built = |e: write_fonts::BuilderError| Error::Write(e.to_string());

    let mut out = FontBuilder::new();
    out.add_table(&Cmap::from_mappings(map).map_err(|e| Error::Write(e.to_string()))?)
        .map_err(built)?;
    out.add_raw(Tag::new(b"glyf"), glyf);
    out.add_raw(
        Tag::new(b"loca"),
        offsets
            .iter()
            .flat_map(|o| o.to_be_bytes())
            .collect::<Vec<u8>>(),
    );

    let ink = |pick: fn(&[i16; 4]) -> i16, best: fn(i16, i16) -> i16| {
        boxes.iter().flatten().map(pick).reduce(best).unwrap_or(0)
    };
    let mut head: write_fonts::tables::head::Head = read(zen.head())?.to_owned_table();
    head.units_per_em = UPEM;
    (head.x_min, head.y_min) = (ink(|b| b[0], i16::min), ink(|b| b[1], i16::min));
    (head.x_max, head.y_max) = (ink(|b| b[2], i16::max), ink(|b| b[3], i16::max));
    head.index_to_loc_format = 1;
    head.checksum_adjustment = 0;
    out.add_table(&head).map_err(built)?;

    let mut maxp: write_fonts::tables::maxp::Maxp = read(zen.maxp())?.to_owned_table();
    maxp.num_glyphs = total;
    // Static and unhinted: no instructions, no composites.
    maxp.max_points = Some(points);
    maxp.max_contours = Some(contours);
    (maxp.max_zones, maxp.max_twilight_points, maxp.max_storage) = (Some(1), Some(0), Some(0));
    (maxp.max_function_defs, maxp.max_instruction_defs) = (Some(0), Some(0));
    (maxp.max_stack_elements, maxp.max_size_of_instructions) = (Some(0), Some(0));
    (maxp.max_component_elements, maxp.max_component_depth) = (Some(0), Some(0));
    (maxp.max_composite_points, maxp.max_composite_contours) = (Some(0), Some(0));
    out.add_table(&maxp).map_err(built)?;

    let mut hhea: write_fonts::tables::hhea::Hhea = read(zen.hhea())?.to_owned_table();
    hhea.number_of_h_metrics = total;
    hhea.advance_width_max = UfWord::new(metrics.iter().map(|m| m.0).max().unwrap_or(0));
    hhea.min_left_side_bearing = FWord::new(ink(|b| b[0], i16::min));
    hhea.x_max_extent = FWord::new(ink(|b| b[2], i16::max));
    hhea.min_right_side_bearing = FWord::new(
        metrics
            .iter()
            .zip(&boxes)
            .filter_map(|(m, b)| {
                let b = (*b)?;
                Some(i64::from(m.0) - i64::from(m.1) - i64::from(b[2]) + i64::from(b[0]))
            })
            .min()
            .map_or(Ok(0), |v| fit(v, "a right side bearing"))?,
    );
    out.add_table(&hhea).map_err(built)?;
    out.add_table(&Hmtx::new(
        metrics
            .iter()
            .map(|&(a, l)| LongMetric::new(a, l))
            .collect(),
        Vec::new(),
    ))
    .map_err(built)?;

    let mut os2: Os2 = read(zen.os2())?.to_owned_table();
    os2.us_weight_class = wght.round() as u16;
    os2.x_avg_char_width = fit(
        metrics.iter().skip(1).map(|m| i64::from(m.0)).sum::<i64>()
            / (metrics.len() as i64 - 1).max(1),
        "the average width",
    )?;
    (os2.ul_unicode_range_1, os2.ul_unicode_range_2) = (0, 0);
    (os2.ul_unicode_range_3, os2.ul_unicode_range_4) = (0, 0);
    os2.us_first_char_index = chars.first().map_or(0, |&c| (c as u32).min(0xffff) as u16);
    os2.us_last_char_index = chars.last().map_or(0, |&c| (c as u32).min(0xffff) as u16);
    out.add_table(&os2).map_err(built)?;

    let mut post: Post = read(zen.post())?.to_owned_table();
    post.version = Version16Dot16::VERSION_3_0;
    (post.num_glyphs, post.glyph_name_index, post.string_data) = (None, None, None);
    out.add_table(&post).map_err(built)?;

    out.add_table(&names(&font)?).map_err(built)?;
    Ok(out.build())
}

/// The path with each on-curve point between two curves moved onto the midpoint of the control
/// points around it, where it was within half a unit of that: `glyf` leaves such a point out,
/// since TrueType implies it. Rounding to whole units had spoilt most of them.
fn implied(path: &BezPath) -> BezPath {
    let mut out = path.elements().to_vec();
    for k in 0..out.len().saturating_sub(1) {
        if let (PathEl::QuadTo(c0, p), PathEl::QuadTo(c1, _)) = (out[k], out[k + 1]) {
            let mid = c0.midpoint(c1);
            if (p.x - mid.x).abs() <= 0.5 && (p.y - mid.y).abs() <= 0.5 {
                out[k] = PathEl::QuadTo(c0, mid);
            }
        }
    }
    BezPath::from_vec(out)
}

/// The names of the font: family "Noto Emoji", Regular, and Noto's copyright and licence lines.
fn names(noto: &FontRef) -> Result<Name, Error> {
    let source = read(noto.name())?;
    let mut records = Vec::new();
    let mut add = |id: u16, text: String| {
        records.push(NameRecord::new(
            3,
            1,
            0x409,
            NameId::new(id),
            OffsetMarker::new(text),
        ));
    };
    let from_noto = |id: u16| {
        source
            .name_record()
            .iter()
            .find(|r| r.name_id() == NameId::new(id) && r.platform_id() == 3)
            .and_then(|r| r.string(source.string_data()).ok())
            .map(|s| s.chars().collect::<String>())
    };
    if let Some(copyright) = from_noto(0) {
        add(0, copyright);
    }
    add(1, "Noto Emoji".into());
    add(2, "Regular".into());
    add(3, "Noto Emoji Regular".into());
    add(4, "Noto Emoji".into());
    add(5, "Version 3.002".into());
    add(6, "NotoEmoji-Regular".into());
    for id in [13, 14] {
        if let Some(text) = from_noto(id) {
            add(id, text);
        }
    }
    Ok(Name::new(records))
}

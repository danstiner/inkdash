use std::collections::BTreeMap;

use read_fonts::tables::cmap::{CmapSubtable, PlatformId};
use read_fonts::tables::glyf::Glyph;
use read_fonts::types::{FWord, GlyphId, GlyphId16, Tag, UfWord};
use read_fonts::{FontData, FontRead, FontRef, TableProvider};
use write_fonts::FontBuilder;
use write_fonts::dump_table;
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::tables::cmap::Cmap;
use write_fonts::tables::glyf::{
    Anchor, Bbox, Component, ComponentFlags, CompositeGlyph, Transform,
};
use write_fonts::tables::head::Head;
use write_fonts::tables::hhea::Hhea;
use write_fonts::tables::hmtx::{Hmtx, LongMetric};
use write_fonts::tables::maxp::Maxp;
use write_fonts::tables::vhea::Vhea;
use write_fonts::tables::vmtx::Vmtx;

use crate::{Error, kern};

/// Tables kept per glyph that `finish` leaves as they are.
const PER_GLYPH: [&[u8; 4]; 11] = [
    b"hdmx", b"LTSH", b"VDMX", b"gvar", b"HVAR", b"VVAR", b"CFF ", b"CFF2", b"EBLC", b"CBLC",
    b"sbix",
];

/// A glyph to add at the end of the font.
#[derive(Clone, Debug)]
pub struct NewGlyph {
    pub advance: u16,
    pub lsb: i16,
    /// The glyph's `glyf` bytes, or None for an empty glyph such as a space.
    pub outline: Option<Vec<u8>>,
    /// The characters that map to it.
    pub codes: Vec<char>,
}

/// The changes to one font, gathered before any table is written.
pub struct Plan<'a> {
    data: &'a [u8],
    font: FontRef<'a>,
    upem: u16,
    map: BTreeMap<char, GlyphId>,
    /// (advance, left side bearing) of the font's own glyphs.
    metrics: Vec<(u16, i16)>,
    new_glyphs: Vec<NewGlyph>,
    advances: BTreeMap<GlyphId, u16>,
    kerning: Vec<kern::Pair>,
}

fn read<T>(r: Result<T, read_fonts::ReadError>) -> Result<T, Error> {
    r.map_err(|e| Error::Read(e.to_string()))
}

pub(crate) fn fit<T: TryFrom<i64>>(n: i64, what: &'static str) -> Result<T, Error> {
    T::try_from(n).map_err(|_| Error::TooBig(what))
}

impl<'a> Plan<'a> {
    pub fn new(data: &'a [u8]) -> Result<Self, Error> {
        let font = read(FontRef::new(data))?;
        let upem = read(font.head())?.units_per_em();
        let count = u32::from(read(font.maxp())?.num_glyphs());
        let hmtx = read(font.hmtx())?;
        let metrics = (0..count)
            .map(|g| {
                let g = GlyphId::new(g);
                (
                    hmtx.advance(g).unwrap_or(0),
                    hmtx.side_bearing(g).unwrap_or(0),
                )
            })
            .collect();
        let map = mappings(&font)?;
        Ok(Plan {
            data,
            font,
            upem,
            map,
            metrics,
            new_glyphs: Vec::new(),
            advances: BTreeMap::new(),
            kerning: Vec::new(),
        })
    }

    pub(crate) fn font(&self) -> &FontRef<'a> {
        &self.font
    }

    pub fn units_per_em(&self) -> u16 {
        self.upem
    }

    /// Whether the font maps `c`, or a glyph added to this plan does.
    pub fn maps(&self, c: char) -> bool {
        self.map.contains_key(&c) || self.new_glyphs.iter().any(|g| g.codes.contains(&c))
    }

    /// The advance of the font's own glyph for `c`.
    pub fn advance_of(&self, c: char) -> Result<u16, Error> {
        let g = self.map.get(&c).ok_or(Error::Missing(c))?;
        Ok(self.metrics[g.to_u32() as usize].0)
    }

    /// Adds a glyph, and gives its id.
    pub fn add(&mut self, glyph: NewGlyph) -> GlyphId {
        self.new_glyphs.push(glyph);
        GlyphId::new((self.metrics.len() + self.new_glyphs.len() - 1) as u32)
    }

    /// The `glyf` bytes of a glyph of the font or one added to this plan.
    fn outline_of(&self, g: GlyphId) -> Result<&[u8], Error> {
        let at = g.to_u32() as usize;
        let old = self.metrics.len();
        if at >= old {
            let new = self
                .new_glyphs
                .get(at - old)
                .ok_or(Error::Read("no such glyph".into()))?;
            return Ok(new.outline.as_deref().unwrap_or(&[]));
        }
        let head = read(self.font.head())?;
        let loca = read(self.font.loca(head.index_to_loc_format() == 1))?;
        let (start, end) = (loca.get_raw(at), loca.get_raw(at + 1));
        let (start, end) = start.zip(end).ok_or(Error::Read("short loca".into()))?;
        read(self.font.glyf())?
            .offset_data()
            .as_bytes()
            .get(start as usize..end as usize)
            .ok_or(Error::Read("loca runs past glyf".into()))
    }

    /// Adds a glyph made of other glyphs of the font or this plan, each shifted by (x, y) font
    /// units: a composite in `glyf`. Its advance is the first part's, and `codes` map to it.
    pub fn add_composite(
        &mut self,
        codes: Vec<char>,
        parts: &[(GlyphId, i16, i16)],
    ) -> Result<GlyphId, Error> {
        let mut composite: Option<CompositeGlyph> = None;
        for (k, &(glyph, x, y)) in parts.iter().enumerate() {
            let own = bounds(self.outline_of(glyph)?).map(|b| [b[0], b[1], b[2], b[3]]);
            let shifted = own.map(|b| Bbox {
                x_min: b[0].saturating_add(x),
                y_min: b[1].saturating_add(y),
                x_max: b[2].saturating_add(x),
                y_max: b[3].saturating_add(y),
            });
            let flags = ComponentFlags {
                use_my_metrics: k == 0,
                ..ComponentFlags::default()
            };
            let component =
                Component::new(glyph, Anchor::Offset { x, y }, Transform::default(), flags);
            let bbox = shifted.unwrap_or_default();
            match &mut composite {
                None => composite = Some(CompositeGlyph::new(component, bbox)),
                // An empty part (a space) adds a component but no ink.
                Some(c) => match shifted {
                    Some(b) => c.add_component(component, b),
                    None => c.add_component(component, c.bbox),
                },
            }
        }
        let composite = composite.ok_or(Error::Unsupported("a composite with no parts".into()))?;
        let first = parts[0].0.to_u32() as usize;
        let old = self.metrics.len();
        let (advance, _) = if first < old {
            self.metrics[first]
        } else {
            let g = &self.new_glyphs[first - old];
            (g.advance, g.lsb)
        };
        let lsb = composite.bbox.x_min;
        let outline = dump_table(&composite).map_err(|e| Error::Write(e.to_string()))?;
        Ok(self.add(NewGlyph {
            advance,
            lsb,
            outline: Some(outline),
            codes,
        }))
    }

    /// Gives the glyph of `c` an advance of `thousandths` of an em; its left side bearing stays.
    pub fn set_advance(&mut self, c: char, thousandths: u16) -> Result<(), Error> {
        let g = *self.map.get(&c).ok_or(Error::Missing(c))?;
        let units = (i64::from(thousandths) * i64::from(self.upem) + 500) / 1000;
        self.advances.insert(g, fit(units, "an advance")?);
        Ok(())
    }

    /// Adds `pairs` (see `Edits::kerning`) to the font's GPOS as a `kern` feature,
    /// next to the features it has. A character the font doesn't map is an error.
    pub fn add_kerning(&mut self, pairs: &[(&str, &str, i16)]) -> Result<(), Error> {
        let glyph = |c: char| -> Result<GlyphId16, Error> {
            // A glyph added to the plan wins over the font's own, as in the finished cmap.
            let g = match self.new_glyphs.iter().rposition(|g| g.codes.contains(&c)) {
                Some(k) => GlyphId::new((self.metrics.len() + k) as u32),
                None => *self.map.get(&c).ok_or(Error::Missing(c))?,
            };
            u16::try_from(g.to_u32())
                .map(GlyphId16::new)
                .map_err(|_| Error::TooBig("a glyph id"))
        };
        for &(left, right, thousandths) in pairs {
            let units = (f64::from(thousandths) * f64::from(self.upem) / 1000.0).round();
            let units: i16 = fit(units as i64, "a kerning value")?;
            for l in left.chars() {
                for r in right.chars() {
                    self.kerning.push(((glyph(l)?, glyph(r)?), units));
                }
            }
        }
        Ok(())
    }

    /// The patched font. Rewrites glyf, loca, hmtx, hhea, maxp, cmap and head (and vmtx and
    /// vhea where there are any, and gpos with kerning); every other table is copied as it is.
    pub fn finish(self) -> Result<Vec<u8>, Error> {
        if self.new_glyphs.is_empty() && self.advances.is_empty() && self.kerning.is_empty() {
            return Ok(self.data.to_vec());
        }
        let font = &self.font;
        let old_count = self.metrics.len();
        let total: u16 = fit(
            (old_count + self.new_glyphs.len()) as i64,
            "the glyph count",
        )?;
        if !self.new_glyphs.is_empty() {
            // Tables with an entry per glyph that this does not rebuild would fall out of step.
            for tag in PER_GLYPH {
                if font.data_for_tag(Tag::new(tag)).is_some() {
                    return Err(Error::Unsupported(format!(
                        "a {} table: adding glyphs would leave it short",
                        String::from_utf8_lossy(tag)
                    )));
                }
            }
            let version = read(font.post())?.version().to_major_minor();
            if version != (3, 0) {
                return Err(Error::Unsupported(format!(
                    "post version {}.{}: adding glyphs needs 3.0, which has no glyph names",
                    version.0, version.1
                )));
            }
        }

        // glyf and loca: the old glyphs as they are, then the new ones, each padded to 4 bytes.
        let head = read(font.head())?;
        let loca = read(font.loca(head.index_to_loc_format() == 1))?;
        let old_glyf = read(font.glyf())?.offset_data().as_bytes();
        let mut offsets = (0..=old_count)
            .map(|i| loca.get_raw(i).ok_or(Error::Read("short loca".into())))
            .collect::<Result<Vec<u32>, _>>()?;
        let end = offsets[old_count] as usize;
        let mut glyf = old_glyf
            .get(..end)
            .ok_or(Error::Read("loca runs past glyf".into()))?
            .to_vec();
        for glyph in &self.new_glyphs {
            if let Some(outline) = &glyph.outline {
                glyf.extend_from_slice(outline);
                glyf.resize(glyf.len().next_multiple_of(4), 0);
            }
            offsets.push(fit(glyf.len() as i64, "glyf")?);
        }
        let boxes: Vec<Option<[i16; 4]>> = offsets
            .windows(2)
            .map(|w| bounds(&glyf[w[0] as usize..w[1] as usize]))
            .collect();
        let short = offsets.iter().all(|&o| o % 2 == 0 && o / 2 <= 0xFFFF);
        let long_loca = head.index_to_loc_format() == 1 || !short;
        let loca_bytes: Vec<u8> = if long_loca {
            offsets.iter().flat_map(|o| o.to_be_bytes()).collect()
        } else {
            offsets
                .iter()
                .flat_map(|o| ((o / 2) as u16).to_be_bytes())
                .collect()
        };

        // The final metrics of every glyph.
        let mut metrics = self.metrics.clone();
        for (g, advance) in &self.advances {
            metrics[g.to_u32() as usize].0 = *advance;
        }
        metrics.extend(self.new_glyphs.iter().map(|g| (g.advance, g.lsb)));

        let mut out = FontBuilder::new();
        let built = |e: write_fonts::BuilderError| Error::Write(e.to_string());

        let mut map = self.map.clone();
        for (k, glyph) in self.new_glyphs.iter().enumerate() {
            for &c in &glyph.codes {
                map.insert(c, GlyphId::new((old_count + k) as u32));
            }
        }
        let cmap = Cmap::from_mappings(map).map_err(|e| Error::Write(e.to_string()))?;
        out.add_table(&cmap).map_err(built)?;

        let mut maxp: Maxp = read(font.maxp())?.to_owned_table();
        maxp.num_glyphs = total;
        let mut head: Head = head.to_owned_table();
        let mut added_outline = false;
        for glyph in &self.new_glyphs {
            let Some(outline) = &glyph.outline else {
                continue;
            };
            added_outline = true;
            let raise = |field: &mut Option<u16>, to: u16| {
                if let Some(v) = field {
                    *v = (*v).max(to);
                }
            };
            match Glyph::read(FontData::new(outline)) {
                Ok(Glyph::Simple(simple)) => {
                    let points = u16::try_from(simple.num_points())
                        .map_err(|_| Error::TooBig("points in a glyph"))?;
                    let contours = u16::try_from(simple.number_of_contours())
                        .map_err(|_| Error::TooBig("contours in a glyph"))?;
                    raise(&mut maxp.max_points, points);
                    raise(&mut maxp.max_contours, contours);
                    raise(
                        &mut maxp.max_size_of_instructions,
                        simple.instruction_length(),
                    );
                }
                Ok(Glyph::Composite(composite)) => {
                    // The totals over the simple glyphs it refers to (a part that is itself a
                    // composite counts as depth, not points).
                    let (mut parts, mut points, mut contours) = (0u16, 0usize, 0usize);
                    for part in composite.components() {
                        parts += 1;
                        let g = part.glyph.to_u32() as usize;
                        let bytes = glyf.get(offsets[g] as usize..offsets[g + 1] as usize);
                        if let Some(Ok(Glyph::Simple(s))) =
                            bytes.map(|b| Glyph::read(FontData::new(b)))
                        {
                            points += s.num_points();
                            contours += s.number_of_contours() as usize;
                        }
                    }
                    let fit16 = |n: usize| {
                        u16::try_from(n).map_err(|_| Error::TooBig("points in a composite"))
                    };
                    raise(&mut maxp.max_component_elements, parts);
                    raise(&mut maxp.max_component_depth, 2);
                    raise(&mut maxp.max_composite_points, fit16(points)?);
                    raise(&mut maxp.max_composite_contours, fit16(contours)?);
                }
                Err(_) => {}
            }
        }
        if added_outline {
            let all = boxes.iter().flatten();
            let fold = |pick: fn(&[i16; 4]) -> i16, best: fn(i16, i16) -> i16| {
                all.clone().map(pick).reduce(best)
            };
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                fold(|b| b[0], i16::min),
                fold(|b| b[1], i16::min),
                fold(|b| b[2], i16::max),
                fold(|b| b[3], i16::max),
            ) {
                (head.x_min, head.y_min, head.x_max, head.y_max) = (x0, y0, x1, y1);
            }
        }
        head.index_to_loc_format = i16::from(long_loca);
        out.add_table(&maxp).map_err(built)?;
        out.add_table(&head).map_err(built)?;
        out.add_raw(Tag::new(b"loca"), loca_bytes);
        out.add_raw(Tag::new(b"glyf"), glyf);

        // hhea's aggregates, from the final metrics and outlines.
        let mut hhea: Hhea = read(font.hhea())?.to_owned_table();
        hhea.number_of_h_metrics = total;
        hhea.advance_width_max = UfWord::new(metrics.iter().map(|m| m.0).max().unwrap_or(0));
        let inked = metrics.iter().zip(&boxes).filter_map(|(m, b)| {
            let b = b.as_ref()?;
            let extent = i64::from(m.1) + i64::from(b[2]) - i64::from(b[0]);
            Some((i64::from(m.1), i64::from(m.0) - extent, extent))
        });
        let inked: Vec<_> = inked.collect();
        if !inked.is_empty() {
            let lsb = inked.iter().map(|i| i.0).min().unwrap();
            let rsb = inked.iter().map(|i| i.1).min().unwrap();
            let extent = inked.iter().map(|i| i.2).max().unwrap();
            hhea.min_left_side_bearing = FWord::new(fit(lsb, "a left side bearing")?);
            hhea.min_right_side_bearing = FWord::new(fit(rsb, "a right side bearing")?);
            hhea.x_max_extent = FWord::new(fit(extent, "the extent")?);
        }
        out.add_table(&hhea).map_err(built)?;
        let long = |m: &[(u16, i16)]| {
            m.iter()
                .map(|&(a, b)| LongMetric::new(a, b))
                .collect::<Vec<_>>()
        };
        out.add_table(&Hmtx::new(long(&metrics), Vec::new()))
            .map_err(built)?;

        if font.data_for_tag(Tag::new(b"vhea")).is_some() {
            let (vhea, vmtx) = (read(font.vhea())?, read(font.vmtx())?);
            let space = self.map.get(&' ').copied().unwrap_or(GlyphId::new(0));
            let height = vmtx.advance(space).unwrap_or(0);
            let ascender = i64::from(vhea.ascender().to_i16());
            let mut vertical: Vec<(u16, i16)> = (0..old_count as u32)
                .map(|g| {
                    let g = GlyphId::new(g);
                    (
                        vmtx.advance(g).unwrap_or(0),
                        vmtx.side_bearing(g).unwrap_or(0),
                    )
                })
                .collect();
            for b in &boxes[old_count..] {
                // An outline hangs from the vertical origin, as the font's ascender says.
                let tsb = b.map_or(Ok(0), |b| fit(ascender - i64::from(b[3]), "a top bearing"))?;
                vertical.push((height, tsb));
            }
            let mut vhea: Vhea = vhea.to_owned_table();
            vhea.number_of_long_ver_metrics = total;
            vhea.advance_height_max = UfWord::new(
                vertical
                    .iter()
                    .map(|m| m.0)
                    .max()
                    .unwrap_or(0)
                    .max(vhea.advance_height_max.to_u16()),
            );
            out.add_table(&vhea).map_err(built)?;
            out.add_table(&Vmtx::new(long(&vertical), Vec::new()))
                .map_err(built)?;
        }

        if !self.kerning.is_empty() {
            out.add_table(&kern::add_kern(font, &self.kerning)?)
                .map_err(built)?;
        }

        out.copy_missing_tables(self.font.clone());
        Ok(out.build())
    }
}

/// The box of a glyph's `glyf` bytes: x min, y min, x max, y max. None for an empty glyph.
fn bounds(glyph: &[u8]) -> Option<[i16; 4]> {
    let at = |i: usize| i16::from_be_bytes([glyph[i], glyph[i + 1]]);
    (glyph.len() >= 10).then(|| [at(2), at(4), at(6), at(8)])
}

/// Every character the font maps, from its Unicode cmap subtables.
fn mappings(font: &FontRef) -> Result<BTreeMap<char, GlyphId>, Error> {
    let cmap = read(font.cmap())?;
    let mut map = BTreeMap::new();
    for record in cmap.encoding_records() {
        let (platform, encoding) = (record.platform_id(), record.encoding_id());
        let unicode = matches!(
            (platform, encoding),
            (PlatformId::Unicode, _) | (PlatformId::Windows, 1 | 10)
        );
        if !unicode {
            return Err(Error::Unsupported(format!(
                "a cmap subtable for platform {platform:?}, encoding {encoding}: only Unicode ones"
            )));
        }
        let table = read(record.subtable(cmap.offset_data()))?;
        if matches!(table, CmapSubtable::Format14(_)) {
            return Err(Error::Unsupported(format!(
                "a variation-selector cmap subtable (platform {platform:?}, encoding {encoding})"
            )));
        }
        for (code, gid) in table.iter() {
            if let Some(c) = char::from_u32(code) {
                map.insert(c, gid);
            }
        }
    }
    Ok(map)
}

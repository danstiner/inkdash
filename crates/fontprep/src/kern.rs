//! Kerning from a text file, as a `kern` feature merged into the font's GPOS.
//!
//! Each line is `left | right | value`: two lists of characters and a value in thousandths of
//! an em, applied to every pair of one left and one right character. `#` starts a comment.

use std::collections::BTreeMap;

use read_fonts::TableProvider;
use read_fonts::types::{GlyphId16, Tag};
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::tables::gpos::{
    Class1Record, Class2Record, Gpos, PairPos, PairPosFormat2, PositionLookup, ValueRecord,
};
use write_fonts::tables::layout::{
    ClassDef, CoverageTable, Feature, FeatureRecord, Lookup, LookupFlag,
};

use crate::Error;

/// One pair adjustment in font units.
pub(crate) type Pair = ((GlyphId16, GlyphId16), i16);

/// One line of kerning text: left characters, right characters, value.
type Rule = (Vec<char>, Vec<char>, i16);

/// The text's lines.
pub(crate) fn parse(text: &str) -> Result<Vec<Rule>, Error> {
    let bad = |line: &str| {
        Error::Unsupported(format!(
            "kerning line {line:?}: want `left | right | value`"
        ))
    };
    let mut rules = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        let [left, right, value] = parts[..] else {
            return Err(bad(line));
        };
        let chars = |s: &str| -> Result<Vec<char>, Error> {
            s.split_whitespace()
                .map(|w| {
                    let mut it = w.chars();
                    match (it.next(), it.next()) {
                        (Some(c), None) => Ok(c),
                        _ => Err(bad(line)),
                    }
                })
                .collect()
        };
        let value = value.trim().parse().map_err(|_| bad(line))?;
        rules.push((chars(left)?, chars(right)?, value));
    }
    Ok(rules)
}

/// The font's GPOS with a `kern` feature added to every script, and the pairs in a class-based
/// pair adjustment lookup. The existing features and lookups stay.
pub(crate) fn add_kern(font: &read_fonts::FontRef, pairs: &[Pair]) -> Result<Gpos, Error> {
    let read = |e: read_fonts::ReadError| Error::Read(e.to_string());
    let mut gpos: Gpos = font.gpos().map_err(read)?.to_owned_table();

    // Left glyphs with the same row share a class, and so do right glyphs with the same column.
    let mut rows: BTreeMap<GlyphId16, BTreeMap<GlyphId16, i16>> = BTreeMap::new();
    let mut columns: BTreeMap<GlyphId16, BTreeMap<GlyphId16, i16>> = BTreeMap::new();
    for &((l, r), v) in pairs {
        rows.entry(l).or_default().insert(r, v);
        columns.entry(r).or_default().insert(l, v);
    }
    let classes = |by: &BTreeMap<GlyphId16, BTreeMap<GlyphId16, i16>>, first: u16| {
        let mut ids: BTreeMap<&BTreeMap<GlyphId16, i16>, u16> = BTreeMap::new();
        let mut of = BTreeMap::new();
        for (g, shape) in by {
            let next = first + ids.len() as u16;
            of.insert(*g, *ids.entry(shape).or_insert(next));
        }
        (of, first + ids.len() as u16)
    };
    // Class 0 of the second glyphs is "any other", so theirs start at 1.
    let (left, left_count) = classes(&rows, 0);
    let (right, right_count) = classes(&columns, 1);
    let mut matrix = vec![vec![0i16; usize::from(right_count)]; usize::from(left_count)];
    for &((l, r), v) in pairs {
        matrix[usize::from(left[&l])][usize::from(right[&r])] = v;
    }
    let records = matrix
        .into_iter()
        .map(|row| {
            Class1Record::new(
                row.into_iter()
                    .map(|v| {
                        Class2Record::new(ValueRecord::new().with_x_advance(v), ValueRecord::new())
                    })
                    .collect(),
            )
        })
        .collect();
    let subtable = PairPosFormat2::new(
        CoverageTable::format_1(left.keys().copied().collect()),
        left.iter().map(|(g, c)| (*g, *c)).collect::<ClassDef>(),
        right.iter().map(|(g, c)| (*g, *c)).collect::<ClassDef>(),
        records,
    );

    let lookups = gpos
        .lookup_list
        .as_mut()
        .ok_or(Error::Unsupported("a GPOS without lookups".into()))?;
    let lookup = u16::try_from(lookups.lookups.len()).map_err(|_| Error::TooBig("lookups"))?;
    lookups.lookups.push(
        PositionLookup::Pair(Lookup::new(
            LookupFlag::empty(),
            vec![PairPos::Format2(subtable)],
        ))
        .into(),
    );

    // The feature list is sorted by tag, so later features move up one place.
    let tag = Tag::new(b"kern");
    let features = gpos
        .feature_list
        .as_mut()
        .ok_or(Error::Unsupported("a GPOS without features".into()))?;
    let at = features
        .feature_records
        .partition_point(|f| f.feature_tag < tag);
    let at16 = u16::try_from(at).map_err(|_| Error::TooBig("features"))?;
    features.feature_records.insert(
        at,
        FeatureRecord::new(tag, Feature::new(None, vec![lookup])),
    );
    let scripts = gpos
        .script_list
        .as_mut()
        .ok_or(Error::Unsupported("a GPOS without scripts".into()))?;
    for record in &mut scripts.script_records {
        let script = &mut *record.script;
        let systems = script
            .default_lang_sys
            .as_mut()
            .into_iter()
            .chain(script.lang_sys_records.iter_mut().map(|r| &mut *r.lang_sys));
        for sys in systems {
            for i in &mut sys.feature_indices {
                *i += u16::from(*i >= at16);
            }
            if sys.required_feature_index != 0xFFFF {
                sys.required_feature_index += u16::from(sys.required_feature_index >= at16);
            }
            sys.feature_indices
                .insert(sys.feature_indices.partition_point(|&i| i < at16), at16);
        }
    }
    Ok(gpos)
}

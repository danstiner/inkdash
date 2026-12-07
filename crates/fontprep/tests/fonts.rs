use fontprep::{Edits, GlyphCopy, NewGlyph, Plan, patch};
use read_fonts::types::{GlyphId, Tag};
use read_fonts::{FontRef, TableProvider};

const FONTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui/fonts/");

/// Each font file, and the degree sign advance Zen's gets (thousandths of an em).
const ALL: [(&str, Option<u16>); 5] = [
    ("ZenKakuGothicAntique-Regular.ttf", Some(439)),
    ("ZenKakuGothicAntique-Medium.ttf", Some(424)),
    ("ZenKakuGothicAntique-Bold.ttf", Some(412)),
    ("ShipporiMinchoB1-Medium.ttf", None),
    ("ShipporiMinchoB1-Bold.ttf", None),
];

fn load(file: &str) -> Vec<u8> {
    std::fs::read(format!("{FONTS}{file}")).unwrap()
}

fn degree<'a>(advance: Option<u16>) -> Edits<'a> {
    Edits {
        advances: advance.map(|a| ('°', a)).into_iter().collect(),
        ..Edits::default()
    }
}

/// (advance, left side bearing, outline x and width) of a glyph; no outline is None.
type Glyph = (u16, i16, Option<(i16, i16)>);

fn glyph(font: &FontRef, g: GlyphId) -> Glyph {
    let loca = font
        .loca(font.head().unwrap().index_to_loc_format() == 1)
        .unwrap();
    let outline = loca
        .get(g, &font.glyf().unwrap())
        .unwrap()
        .into_glyph()
        .map(|o| (o.x_min(), o.x_max() - o.x_min()));
    let hmtx = font.hmtx().unwrap();
    (
        hmtx.advance(g).unwrap(),
        hmtx.side_bearing(g).unwrap(),
        outline,
    )
}

fn gid(font: &FontRef, c: char) -> Option<GlyphId> {
    font.cmap().unwrap().map_codepoint(c as u32)
}

fn count(font: &FontRef) -> u16 {
    font.maxp().unwrap().num_glyphs()
}

fn entries(font: &FontRef) -> Vec<(u32, GlyphId)> {
    let cmap = font.cmap().unwrap();
    let mut all: Vec<_> = cmap
        .encoding_records()
        .iter()
        .flat_map(|r| r.subtable(cmap.offset_data()).unwrap().iter())
        .collect();
    all.sort();
    all.dedup();
    all
}

fn tags(font: &FontRef) -> Vec<Tag> {
    font.table_directory
        .table_records()
        .iter()
        .map(|r| r.tag())
        .collect()
}

/// The tables a patch rewrites; every other one is copied.
const REWRITTEN: [&[u8; 4]; 8] = [
    b"cmap", b"maxp", b"head", b"loca", b"hhea", b"hmtx", b"vhea", b"vmtx",
];

const EMPTY: char = '\u{E000}';
const COPY: char = '\u{E001}';

/// The font with two glyphs added through a plan: an empty one, and a copy of "a".
fn with_glyphs(file: &str) -> Vec<u8> {
    let data = load(file);
    let font = FontRef::new(&data).unwrap();
    let a = gid(&font, 'a').unwrap().to_u32() as usize;
    let loca = font
        .loca(false)
        .ok()
        .filter(|_| font.head().unwrap().index_to_loc_format() == 0);
    let loca = loca.unwrap_or_else(|| font.loca(true).unwrap());
    let (start, end) = (loca.get_raw(a).unwrap(), loca.get_raw(a + 1).unwrap());
    let outline =
        font.glyf().unwrap().offset_data().as_bytes()[start as usize..end as usize].to_vec();
    let (advance, lsb, _) = glyph(&font, GlyphId::new(a as u32));
    let mut plan = Plan::new(&data).unwrap();
    plan.add(NewGlyph {
        advance: 300,
        lsb: 0,
        outline: None,
        codes: vec![EMPTY],
    });
    plan.add(NewGlyph {
        advance,
        lsb,
        outline: Some(outline),
        codes: vec![COPY],
    });
    plan.finish().unwrap()
}

#[test]
fn zens_degree_sign_gets_its_advance_and_keeps_its_left_bearing() {
    for (file, advance) in ALL.iter().filter_map(|(f, a)| Some((f, (*a)?))) {
        let before = load(file);
        let after = patch(&before, &degree(Some(advance))).unwrap();
        let (old, new) = (
            FontRef::new(&before).unwrap(),
            FontRef::new(&after).unwrap(),
        );
        let g = gid(&old, '°').unwrap();
        let (was, now) = (glyph(&old, g), glyph(&new, g));
        assert_eq!(now.0, advance, "{file}");
        assert_ne!(now.0, was.0, "{file}");
        assert_eq!((now.1, now.2), (was.1, was.2), "{file}");
        assert_eq!(count(&old), count(&new));
    }
}

#[test]
fn every_other_glyph_and_mapping_is_kept() {
    for (file, advance) in ALL {
        let before = load(file);
        let after = patch(&before, &degree(advance)).unwrap();
        let (old, new) = (
            FontRef::new(&before).unwrap(),
            FontRef::new(&after).unwrap(),
        );
        let changed = advance.map(|_| gid(&old, '°').unwrap());
        for g in (0..count(&old)).map(|g| GlyphId::new(g.into())) {
            if Some(g) != changed {
                assert_eq!(glyph(&old, g), glyph(&new, g), "{file} {g}");
            }
        }
        assert_eq!(entries(&old), entries(&new), "{file}");
        for tag in tags(&old) {
            if REWRITTEN.iter().any(|t| Tag::new(t) == tag) {
                continue;
            }
            assert_eq!(
                old.data_for_tag(tag).map(|d| d.as_bytes()),
                new.data_for_tag(tag).map(|d| d.as_bytes()),
                "{file} {tag}"
            );
        }
    }
}

#[test]
fn nothing_to_change_returns_the_input() {
    let font = load(ALL[3].0);
    assert_eq!(patch(&font, &Edits::default()).unwrap(), font);
}

#[test]
fn the_same_input_gives_the_same_bytes() {
    let font = load(ALL[1].0);
    let edits = degree(Some(424));
    assert_eq!(patch(&font, &edits).unwrap(), patch(&font, &edits).unwrap());
    assert_eq!(with_glyphs(ALL[1].0), with_glyphs(ALL[1].0));
}

#[test]
fn an_edit_for_a_missing_character_is_an_error() {
    let edits = Edits {
        advances: vec![('€', 500)],
        ..Edits::default()
    };
    assert!(patch(&load(ALL[3].0), &edits).is_err());
}

#[test]
fn added_glyphs_are_mapped_and_drawn_as_given() {
    for (file, _) in ALL {
        let before = load(file);
        let after = with_glyphs(file);
        let (old, new) = (
            FontRef::new(&before).unwrap(),
            FontRef::new(&after).unwrap(),
        );
        let n = count(&old);
        assert_eq!(count(&new), n + 2, "{file}");
        assert_eq!(gid(&new, EMPTY), Some(GlyphId::new(n.into())));
        assert_eq!(gid(&new, COPY), Some(GlyphId::new(u32::from(n) + 1)));
        assert_eq!(
            glyph(&new, GlyphId::new(n.into())),
            (300, 0, None),
            "{file}"
        );
        let a = glyph(&old, gid(&old, 'a').unwrap());
        assert_eq!(glyph(&new, GlyphId::new(u32::from(n) + 1)), a, "{file}");
        // The cmap is the old entries plus the two.
        let mut want = entries(&old);
        want.push((EMPTY as u32, GlyphId::new(n.into())));
        want.push((COPY as u32, GlyphId::new(u32::from(n) + 1)));
        want.sort();
        assert_eq!(entries(&new), want, "{file}");
        // Old glyphs are as they were.
        for g in (0..n).map(|g| GlyphId::new(g.into())) {
            assert_eq!(glyph(&old, g), glyph(&new, g), "{file} {g}");
        }
        // The new vertical rows: the space's height, no top bearing for the empty glyph.
        let (vo, vn) = (old.vmtx().unwrap(), new.vmtx().unwrap());
        let space = gid(&old, ' ').unwrap();
        for g in [n, n + 1] {
            assert_eq!(vn.advance(GlyphId::new(g.into())), vo.advance(space));
        }
        assert_eq!(vn.side_bearing(GlyphId::new(n.into())), Some(0));
        // Every table but these is as it was.
        assert_eq!(tags(&old), tags(&new), "{file}");
        for tag in tags(&old) {
            if !REWRITTEN.iter().any(|t| Tag::new(t) == tag) && tag != Tag::new(b"glyf") {
                assert_eq!(
                    old.data_for_tag(tag).map(|d| d.as_bytes()),
                    new.data_for_tag(tag).map(|d| d.as_bytes()),
                    "{file} {tag}"
                );
            }
        }
        // The old glyphs' bytes are the start of the new glyf.
        let (go, gn) = (old.glyf().unwrap(), new.glyf().unwrap());
        assert!(
            gn.offset_data()
                .as_bytes()
                .starts_with(go.offset_data().as_bytes())
        );
    }
}

fn sum(bytes: &[u8]) -> u32 {
    bytes
        .chunks(4)
        .map(|c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            u32::from_be_bytes(w)
        })
        .fold(0, u32::wrapping_add)
}

#[test]
fn checksums_are_valid() {
    for (file, advance) in ALL {
        let outputs = [
            with_glyphs(file),
            patch(&load(file), &degree(advance)).unwrap(),
        ];
        for after in outputs {
            let font = FontRef::new(&after).unwrap();
            for r in font.table_directory.table_records() {
                let mut data = font.data_for_tag(r.tag()).unwrap().as_bytes().to_vec();
                if r.tag() == Tag::new(b"head") {
                    data[8..12].fill(0);
                }
                assert_eq!(sum(&data), r.checksum(), "{file} {}", r.tag());
            }
            assert_eq!(sum(&after), 0xB1B0_AFBA, "{file}");
        }
    }
}

#[test]
fn the_aggregates_equal_a_recompute() {
    for (file, advance) in ALL {
        let outputs = [
            with_glyphs(file),
            patch(&load(file), &degree(advance)).unwrap(),
        ];
        for after in outputs {
            if after == load(file) {
                continue; // nothing edited
            }
            let font = FontRef::new(&after).unwrap();
            let (mut width, mut lsbs, mut rsbs, mut extents) = (0, vec![], vec![], vec![]);
            for g in 0..count(&font) {
                let (advance, lsb, outline) = glyph(&font, GlyphId::new(g.into()));
                width = width.max(advance);
                if let Some((_, w)) = outline {
                    lsbs.push(lsb);
                    extents.push(lsb + w);
                    rsbs.push(advance as i16 - lsb - w);
                }
            }
            let h = font.hhea().unwrap();
            assert_eq!(h.advance_width_max().to_u16(), width, "{file}");
            assert_eq!(
                h.min_left_side_bearing().to_i16(),
                *lsbs.iter().min().unwrap()
            );
            assert_eq!(
                h.min_right_side_bearing().to_i16(),
                *rsbs.iter().min().unwrap()
            );
            assert_eq!(h.x_max_extent().to_i16(), *extents.iter().max().unwrap());
            assert_eq!(h.number_of_h_metrics(), count(&font));
        }
    }
}

/// The ink width and cap height of `+` and `H` in the Source Sans file at `location`, from
/// skrifa's outlines (so independent of the code under test), in the source's own units.
fn source_proportion(source: &[u8], location: &[(&str, f32)]) -> f64 {
    use skrifa::instance::{LocationRef, Size};
    use skrifa::outline::{DrawSettings, OutlinePen};
    use skrifa::{MetadataProvider, raw};

    #[derive(Default)]
    struct Extent(Option<[f32; 4]>);
    impl Extent {
        fn add(&mut self, x: f32, y: f32) {
            let b = self.0.get_or_insert([x, y, x, y]);
            *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
    }
    impl OutlinePen for Extent {
        fn move_to(&mut self, x: f32, y: f32) {
            self.add(x, y);
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.add(x, y);
        }
        fn quad_to(&mut self, _: f32, _: f32, x: f32, y: f32) {
            self.add(x, y);
        }
        fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, x: f32, y: f32) {
            self.add(x, y);
        }
        fn close(&mut self) {}
    }

    let font = raw::FontRef::new(source).unwrap();
    let location = font.axes().location(location.iter().copied());
    let extent = |c: char| {
        let outline = font
            .outline_glyphs()
            .get(font.charmap().map(c).unwrap())
            .unwrap();
        let mut pen = Extent::default();
        let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::from(&location));
        outline.draw(settings, &mut pen).unwrap();
        pen.0.unwrap()
    };
    let (plus, cap) = (extent('+'), extent('H'));
    f64::from(plus[2] - plus[0]) / f64::from(cap[3])
}

#[test]
fn a_copied_plus_is_a_new_glyph_in_the_sources_proportion() {
    let source = std::fs::read(format!("{FONTS}source/SourceSans3[wght].ttf")).unwrap();
    let location = [("wght", 413.0)];
    let before = load("ZenKakuGothicAntique-Medium.ttf");
    let edits = Edits {
        copies: vec![GlyphCopy {
            font: &source,
            location: &location,
            chars: &['+'],
        }],
        ..Edits::default()
    };
    let after = patch(&before, &edits).unwrap();
    let (old, new) = (
        FontRef::new(&before).unwrap(),
        FontRef::new(&after).unwrap(),
    );

    // One glyph more, at the end, which `+` now maps to; the old one is still there.
    let (was, now) = (gid(&old, '+').unwrap(), gid(&new, '+').unwrap());
    assert_eq!(now.to_u32(), u32::from(count(&old)));
    assert_eq!(count(&new), count(&old) + 1);
    assert_eq!(glyph(&old, was), glyph(&new, was));

    let ink = |font: &FontRef, c: char| glyph(font, gid(font, c).unwrap()).2.unwrap().1;
    let cap_height = {
        let loca = new
            .loca(new.head().unwrap().index_to_loc_format() == 1)
            .unwrap();
        let h = loca
            .get(gid(&new, 'H').unwrap(), &new.glyf().unwrap())
            .unwrap();
        f64::from(h.into_glyph().unwrap().y_max())
    };
    let got = f64::from(ink(&new, '+')) / cap_height;
    let want = source_proportion(&source, &location);
    assert!(
        (got / want - 1.0).abs() < 0.03,
        "ink width / cap height {got:.3}, Source's {want:.3}"
    );
    assert!(
        f64::from(ink(&old, '+')) / cap_height > 0.9,
        "stock Zen's was wider"
    );

    // Everything else is as it was.
    for g in (0..count(&old)).map(|g| GlyphId::new(g.into())) {
        assert_eq!(glyph(&old, g), glyph(&new, g), "{g}");
    }
    let mut mapped = entries(&old);
    mapped.retain(|&(c, _)| c != '+' as u32);
    let mut kept = entries(&new);
    kept.retain(|&(c, _)| c != '+' as u32);
    assert_eq!(mapped, kept);
    for tag in tags(&old) {
        if REWRITTEN
            .iter()
            .chain(&[b"glyf"])
            .any(|t| Tag::new(t) == tag)
        {
            continue;
        }
        assert_eq!(
            old.data_for_tag(tag).map(|d| d.as_bytes()),
            new.data_for_tag(tag).map(|d| d.as_bytes()),
            "{tag}"
        );
    }
}

#[test]
fn a_character_the_source_lacks_is_an_error() {
    let source = std::fs::read(format!("{FONTS}source/SourceSans3[wght].ttf")).unwrap();
    let edits = Edits {
        copies: vec![GlyphCopy {
            font: &source,
            location: &[],
            chars: &['\u{E000}'],
        }],
        ..Edits::default()
    };
    assert!(matches!(
        patch(&load("ZenKakuGothicAntique-Medium.ttf"), &edits),
        Err(fontprep::Error::Missing('\u{E000}'))
    ));
}

#[test]
fn adding_glyphs_is_refused_when_a_per_glyph_table_would_fall_short() {
    let data = load("ZenKakuGothicAntique-Medium.ttf");
    let font = FontRef::new(&data).unwrap();
    let mut builder = write_fonts::FontBuilder::new();
    builder.add_raw(Tag::new(b"hdmx"), vec![0u8; 8]);
    builder.copy_missing_tables(font);
    let with_hdmx = builder.build();
    let mut plan = Plan::new(&with_hdmx).unwrap();
    plan.add(NewGlyph {
        advance: 300,
        lsb: 0,
        outline: None,
        codes: vec![EMPTY],
    });
    let Err(fontprep::Error::Unsupported(what)) = plan.finish() else {
        panic!("not refused");
    };
    assert!(what.contains("hdmx"), "{what}");
}

const KERN: &[(&str, &str, i16)] = &[
    ("T", "aeouyé", -60),
    ("WVY", "aeo", -45),
    ("P", ".,", -80),
    ("A", "TVWY", -50),
    ("TVWY", "A", -50),
    ("L", "’”", -70),
];

fn kerned(file: &str) -> Vec<u8> {
    let edits = Edits {
        kerning: KERN,
        ..Edits::default()
    };
    patch(&load(file), &edits).unwrap()
}

/// The x advance change the font's `kern` feature gives `left` followed by `right`.
fn kern_of(font: &FontRef, left: char, right: char) -> i16 {
    use read_fonts::tables::gpos::PairPos;
    let (l, r) = (gid(font, left).unwrap(), gid(font, right).unwrap());
    let gpos = font.gpos().unwrap();
    let list = gpos.lookup_list().unwrap();
    let mut found = 0;
    for rec in gpos.feature_list().unwrap().feature_records() {
        if rec.feature_tag() != Tag::new(b"kern") {
            continue;
        }
        let feature = rec
            .feature(gpos.feature_list().unwrap().offset_data())
            .unwrap();
        for index in feature.lookup_list_indices() {
            let lookup = list.lookups().get(index.get() as usize).unwrap();
            let read_fonts::tables::gpos::PositionLookup::Pair(lookup) = lookup else {
                continue;
            };
            for sub in lookup.subtables().iter() {
                let PairPos::Format2(sub) = sub.unwrap() else {
                    continue;
                };
                if sub.coverage().unwrap().get(l).is_none() {
                    continue;
                }
                let c1 = sub.class_def1().unwrap().get(l);
                let c2 = sub.class_def2().unwrap().get(r);
                let record = sub.class1_records().get(c1 as usize).unwrap();
                let record = record.class2_records().get(c2 as usize).unwrap();
                found += record.value_record1().x_advance().unwrap_or(0);
            }
        }
    }
    found
}

fn tag_list(font: &FontRef) -> Vec<String> {
    let gpos = font.gpos().unwrap();
    gpos.feature_list()
        .unwrap()
        .feature_records()
        .iter()
        .map(|r| r.feature_tag().to_string())
        .collect()
}

#[test]
fn kerning_pairs_are_in_the_new_gpos() {
    for file in ["ShipporiMinchoB1-Medium.ttf", "ShipporiMinchoB1-Bold.ttf"] {
        let data = kerned(file);
        let font = FontRef::new(&data).unwrap();
        assert_eq!(kern_of(&font, 'T', 'o'), -60, "{file}");
        assert_eq!(kern_of(&font, 'T', 'é'), -60, "{file}");
        assert_eq!(kern_of(&font, 'W', 'a'), -45, "{file}");
        assert_eq!(kern_of(&font, 'A', 'V'), -50, "{file}");
        assert_eq!(kern_of(&font, 'V', 'A'), -50, "{file}");
        assert_eq!(kern_of(&font, 'L', '’'), -70, "{file}");
        assert_eq!(kern_of(&font, 'P', ','), -80, "{file}");
        assert_eq!(kern_of(&font, 'H', 'o'), 0, "{file}");
        assert_eq!(kern_of(&font, 'o', 'T'), 0, "{file}");
        assert_eq!(kern_of(&font, 'T', 'A'), -50, "{file}");
    }
}

#[test]
fn kerning_keeps_the_other_features_and_tables() {
    let file = "ShipporiMinchoB1-Medium.ttf";
    let before = load(file);
    let after = kerned(file);
    let (old, new) = (
        FontRef::new(&before).unwrap(),
        FontRef::new(&after).unwrap(),
    );
    let features = tag_list(&new);
    for kept in tag_list(&old) {
        assert!(features.contains(&kept), "{kept}");
    }
    assert_eq!(features.len(), tag_list(&old).len() + 1);
    assert!(features.contains(&"kern".to_string()));
    assert_eq!(count(&old), count(&new));
    assert_eq!(entries(&old), entries(&new));
    for t in tags(&old) {
        if [
            b"GPOS", b"head", b"maxp", b"hhea", b"hmtx", b"loca", b"cmap",
        ]
        .contains(&&t.to_be_bytes())
        {
            continue;
        }
        assert_eq!(
            old.data_for_tag(t).unwrap().as_bytes(),
            new.data_for_tag(t).unwrap().as_bytes(),
            "{t}"
        );
    }
    assert_eq!(tags(&old), tags(&new));
    assert!(new.data_for_tag(Tag::new(b"GSUB")).is_some());
}

#[test]
fn kerning_is_deterministic() {
    let file = "ShipporiMinchoB1-Bold.ttf";
    let a = kerned(file);
    assert_eq!(a, kerned(file));
}

#[test]
fn kerning_applies_with_added_glyphs() {
    let data = with_glyphs("ShipporiMinchoB1-Medium.ttf");
    let mut plan = Plan::new(&data).unwrap();
    plan.add_kerning(&[("T", "o", -60)]).unwrap();
    let out = plan.finish().unwrap();
    let font = FontRef::new(&out).unwrap();
    assert_eq!(kern_of(&font, 'T', 'o'), -60);
    assert_eq!(gid(&font, COPY).unwrap().to_u32(), count(&font) as u32 - 1);
}

#[test]
fn an_unknown_kerning_character_is_an_error() {
    let data = load("ShipporiMinchoB1-Medium.ttf");
    let mut plan = Plan::new(&data).unwrap();
    assert!(matches!(
        plan.add_kerning(&[("T", "o\u{E123}", -60)]),
        Err(fontprep::Error::Missing('\u{E123}'))
    ));
}

#[test]
fn a_merge_leaves_out_spaces_marks_format_characters_and_controls() {
    for c in [
        '\u{200a}', '\u{2009}', '\u{202f}', '\u{205f}', '\u{a0}', '\u{2028}', '\u{300}', '\u{488}',
        '\u{ad}', '\u{200b}', '\u{2060}', '\u{85}',
    ] {
        assert!(fontprep::excluded(c), "U+{:04X}", c as u32);
    }
    for c in ['a', 'é', 'Ж', 'ω', '€', '–', '…', '→', '₿'] {
        assert!(!fontprep::excluded(c), "{c}");
    }
}

#[test]
fn lacking_is_what_the_source_has_and_the_font_does_not() {
    let own = load("ZenKakuGothicAntique-Medium.ttf");
    let source = std::fs::read(format!("{FONTS}source/SourceSans3[wght].ttf")).unwrap();
    let all = ['\u{80}'..='\u{4ff}', '\u{2000}'..='\u{22ff}'];
    let lacking = fontprep::lacking(&own, &source, &all).unwrap();
    let (own, source) = (FontRef::new(&own).unwrap(), FontRef::new(&source).unwrap());
    for c in ['Ж', 'ω', '€'] {
        assert!(lacking.contains(&c), "{c}");
    }
    for c in ['é', 'a', '\u{200a}', '\u{300}', '\u{ad}'] {
        assert!(!lacking.contains(&c), "{c}");
    }
    for &c in &lacking {
        assert!(gid(&own, c).is_none(), "{c} is the font's own");
        assert!(gid(&source, c).is_some(), "{c} is not the source's");
    }
}

#[test]
fn kerning_reaches_a_glyph_copied_in_the_same_patch() {
    let source = std::fs::read(format!("{FONTS}source/SourceSerif4[opsz,wght].ttf")).unwrap();
    let location = [("opsz", 16.0), ("wght", 374.0)];
    let edits = Edits {
        copies: vec![GlyphCopy {
            font: &source,
            location: &location,
            chars: &['Ŵ'],
        }],
        kerning: &[("Ŵ", "o", -60)],
        ..Edits::default()
    };
    let out = patch(&load("ShipporiMinchoB1-Medium.ttf"), &edits).unwrap();
    let font = FontRef::new(&out).unwrap();
    assert_eq!(kern_of(&font, 'Ŵ', 'o'), -60);
}

#[test]
fn kerning_is_in_the_default_script_so_greek_and_cyrillic_are_not_shut_out() {
    for file in ["ShipporiMinchoB1-Medium.ttf", "ShipporiMinchoB1-Bold.ttf"] {
        let data = kerned(file);
        let font = FontRef::new(&data).unwrap();
        let gpos = font.gpos().unwrap();
        let (scripts, features) = (gpos.script_list().unwrap(), gpos.feature_list().unwrap());
        let record = scripts
            .script_records()
            .iter()
            .find(|r| r.script_tag() == Tag::new(b"DFLT"))
            .expect("a DFLT script");
        let script = record.script(scripts.offset_data()).unwrap();
        let default = script.default_lang_sys().unwrap().unwrap();
        let has_kern = default.feature_indices().iter().any(|i| {
            features.feature_records()[i.get() as usize].feature_tag() == Tag::new(b"kern")
        });
        assert!(has_kern, "{file}");
    }
}

/// The contour count in a glyph's header: negative for a composite.
fn contour_count(font: &FontRef, g: GlyphId) -> i16 {
    let head = font.head().unwrap();
    let loca = font.loca(head.index_to_loc_format() == 1).unwrap();
    let at = g.to_u32() as usize;
    let (start, end) = (loca.get_raw(at).unwrap(), loca.get_raw(at + 1).unwrap());
    let bytes = &font.glyf().unwrap().offset_data().as_bytes()[start as usize..end as usize];
    if bytes.is_empty() {
        0
    } else {
        i16::from_be_bytes([bytes[0], bytes[1]])
    }
}

#[test]
fn a_composite_refers_to_other_glyphs_and_takes_the_first_ones_advance() {
    let data = load("ShipporiMinchoB1-Medium.ttf");
    let font = FontRef::new(&data).unwrap();
    let (a, e) = (gid(&font, 'a').unwrap(), gid(&font, 'e').unwrap());
    let mut plan = Plan::new(&data).unwrap();
    plan.add_composite(vec![COPY], &[(a, 0, 0), (e, 300, 150)])
        .unwrap();
    let out = plan.finish().unwrap();
    let font = FontRef::new(&out).unwrap();
    let g = gid(&font, COPY).unwrap();
    assert_eq!(contour_count(&font, g), -1);
    let (advance, lsb, _) = glyph(&font, g);
    assert_eq!(advance, glyph(&font, a).0);
    // The box is the union of both parts, the second moved by (300, 150).
    let (first, second) = (bbox(&font, a), bbox(&font, e));
    let (x0, y1) = (first[0].min(second[0] + 300), first[3].max(second[3] + 150));
    assert_eq!(lsb, x0);
    assert_eq!(bbox(&font, g)[3], y1);
    let maxp = font.maxp().unwrap();
    assert!(maxp.max_component_elements().unwrap() >= 2);
    assert!(maxp.max_component_depth().unwrap() >= 1);
    assert!(maxp.max_composite_points().unwrap() > 0);
}

fn bbox(font: &FontRef, g: GlyphId) -> [i16; 4] {
    let head = font.head().unwrap();
    let loca = font.loca(head.index_to_loc_format() == 1).unwrap();
    let at = g.to_u32() as usize;
    let (start, end) = (loca.get_raw(at).unwrap(), loca.get_raw(at + 1).unwrap());
    let b = &font.glyf().unwrap().offset_data().as_bytes()[start as usize..end as usize];
    let at = |i: usize| i16::from_be_bytes([b[i], b[i + 1]]);
    [at(2), at(4), at(6), at(8)]
}

/// The letters `compose_glyphs` copies whole, and how many it was asked for.
fn composed(file: &str, source: &str, location: &[(&str, f32)]) -> (Vec<u8>, usize, String) {
    let own = load(file);
    let source = std::fs::read(format!("{FONTS}source/{source}")).unwrap();
    let ranges = ['\u{100}'..='\u{17f}', '\u{218}'..='\u{21b}'];
    let chars = fontprep::lacking(&own, &source, &ranges).unwrap();
    let mut plan = Plan::new(&own).unwrap();
    let copy = GlyphCopy {
        font: &source,
        location,
        chars: &chars,
    };
    let whole = plan.compose_glyphs(&copy).unwrap();
    (
        plan.finish().unwrap(),
        chars.len(),
        whole.into_iter().collect(),
    )
}

#[test]
fn accented_letters_are_our_base_plus_a_mark_where_source_builds_them_so() {
    let sans = composed(
        "ZenKakuGothicAntique-Medium.ttf",
        "SourceSans3[wght].ttf",
        &[("wght", 413.0)],
    );
    let serif = composed(
        "ShipporiMinchoB1-Bold.ttf",
        "SourceSerif4[opsz,wght].ttf",
        &[("opsz", 16.0), ("wght", 493.0)],
    );
    // Whole: no base to build on, or the accent drawn into the letter.
    assert_eq!((sans.1, sans.2.as_str()), (124, "ĐđĦħĲĳĵĸĿŀŁłŉŊŋŦŧſ"));
    assert_eq!((serif.1, serif.2.as_str()), (123, "ďĐđģĦħĵĸĽľĿŀŁłŉŊŋťſ"));
    for (data, whole) in [(&sans.0, &sans.2), (&serif.0, &serif.2)] {
        let font = FontRef::new(data).unwrap();
        for c in "ťžŠěřůąŁ".chars() {
            let g = gid(&font, c).unwrap();
            assert_eq!(contour_count(&font, g) < 0, !whole.contains(c), "{c}");
        }
        // The accent of ž rises above the base letter.
        let (z, plain) = (gid(&font, 'ž').unwrap(), gid(&font, 'z').unwrap());
        assert!(bbox(&font, z)[3] > bbox(&font, plain)[3]);
    }
    // The marks have no character: only the letters were added to the map.
    let font = FontRef::new(&sans.0).unwrap();
    assert!(gid(&font, '\u{301}').is_none());
}

#[test]
fn kerning_reaches_a_composed_letter_and_its_outline_matches_its_box() {
    use skrifa::MetadataProvider;
    use skrifa::instance::{LocationRef, Size};
    use skrifa::outline::{DrawSettings, OutlinePen};
    #[derive(Default)]
    struct Top(f32);
    impl OutlinePen for Top {
        fn move_to(&mut self, _: f32, y: f32) {
            self.0 = self.0.max(y);
        }
        fn line_to(&mut self, _: f32, y: f32) {
            self.0 = self.0.max(y);
        }
        fn quad_to(&mut self, _: f32, _: f32, _: f32, y: f32) {
            self.0 = self.0.max(y);
        }
        fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, y: f32) {
            self.0 = self.0.max(y);
        }
        fn close(&mut self) {}
    }
    let source = std::fs::read(format!("{FONTS}source/SourceSerif4[opsz,wght].ttf")).unwrap();
    let location = [("opsz", 16.0), ("wght", 374.0)];
    let edits = Edits {
        composes: vec![GlyphCopy {
            font: &source,
            location: &location,
            chars: &['ě'],
        }],
        kerning: &[("T", "ě", -60)],
        ..Edits::default()
    };
    let data = patch(&load("ShipporiMinchoB1-Medium.ttf"), &edits).unwrap();
    let font = FontRef::new(&data).unwrap();
    assert_eq!(kern_of(&font, 'T', 'ě'), -60);
    let g = gid(&font, 'ě').unwrap();
    assert!(contour_count(&font, g) < 0);
    let skrifa_font = skrifa::FontRef::new(&data).unwrap();
    let outline = skrifa_font
        .outline_glyphs()
        .get(skrifa::GlyphId::new(g.to_u32()))
        .unwrap();
    let mut top = Top::default();
    outline
        .draw(
            DrawSettings::unhinted(Size::unscaled(), LocationRef::default()),
            &mut top,
        )
        .unwrap();
    assert!((top.0 - f32::from(bbox(&font, g)[3])).abs() <= 1.0);
}

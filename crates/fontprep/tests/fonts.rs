use fontprep::{Edits, patch};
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

fn degree(advance: Option<u16>) -> Edits {
    Edits {
        advances: advance.map(|a| ('°', a)).into_iter().collect(),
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
/// The tables a patch rewrites (head only for its checksum adjustment); the rest are copied.
const REWRITTEN: [&[u8; 4]; 3] = [b"head", b"hhea", b"hmtx"];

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
}

#[test]
fn an_edit_for_a_missing_character_is_an_error() {
    let edits = Edits {
        advances: vec![('€', 500)],
    };
    assert!(patch(&load(ALL[3].0), &edits).is_err());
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
        {
            let after = patch(&load(file), &degree(advance)).unwrap();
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
        {
            let after = patch(&load(file), &degree(advance)).unwrap();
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

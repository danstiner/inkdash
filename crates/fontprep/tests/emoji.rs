use fontprep::{emoji_font, emoji_set};
use read_fonts::types::Tag;
use read_fonts::{FontRef, TableProvider};

const FONTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui/fonts/");

fn load(file: &str) -> Vec<u8> {
    std::fs::read(format!("{FONTS}{file}")).unwrap()
}

/// The emoji font cut to the characters no Zen Medium glyph covers, and its source and metrics.
fn build() -> (Vec<u8>, Vec<u8>, Vec<char>) {
    let noto = load("source/NotoEmoji[wght].ttf");
    let zen = load("ZenKakuGothicAntique-Medium.ttf");
    let chars = emoji_set(&noto, &[&zen]).unwrap();
    (emoji_font(&noto, &zen, 500.0, &chars).unwrap(), zen, chars)
}

#[test]
fn the_set_is_the_single_code_point_emoji_without_the_ones_text_fonts_have() {
    let (_, _, chars) = build();
    assert!(chars.len() > 1300, "{}", chars.len());
    for c in ['🎂', '☀', '🍝', '❤', '✅'] {
        assert!(chars.contains(&c), "{c}");
    }
    // Text, components and ASCII are not in it.
    for c in [
        '©',
        '®',
        '™',
        '#',
        '1',
        '🇳',
        '🏽',
        '🦰',
        '\u{200d}',
        '\u{fe0f}',
        '\u{e0067}',
    ] {
        assert!(!chars.contains(&c), "{c:?}");
    }
    assert!(chars.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn a_character_a_text_font_has_stays_out() {
    let noto = load("source/NotoEmoji[wght].ttf");
    let sans = load("source/SourceSans3[wght].ttf");
    let all = emoji_set(&noto, &[]).unwrap();
    let rest = emoji_set(&noto, &[&sans]).unwrap();
    // Source Sans has the double exclamation mark and the arrows; Noto has them too.
    for c in ['\u{203c}', '\u{2194}'] {
        assert!(all.contains(&c) && !rest.contains(&c), "{c:?}");
    }
    assert!(rest.contains(&'🎂'));
}

#[test]
fn the_font_is_static_at_500_with_zens_vertical_metrics() {
    let (bytes, zen, chars) = build();
    let (font, zen) = (FontRef::new(&bytes).unwrap(), FontRef::new(&zen).unwrap());
    assert_eq!(font.head().unwrap().units_per_em(), 1000);
    assert_eq!(font.os2().unwrap().us_weight_class(), 500);
    let (h, z) = (font.hhea().unwrap(), zen.hhea().unwrap());
    assert_eq!(
        (h.ascender(), h.descender(), h.line_gap()),
        (z.ascender(), z.descender(), z.line_gap())
    );
    let (o, zo) = (font.os2().unwrap(), zen.os2().unwrap());
    assert_eq!(
        (
            o.s_typo_ascender(),
            o.s_typo_descender(),
            o.us_win_ascent(),
            o.us_win_descent()
        ),
        (
            zo.s_typo_ascender(),
            zo.s_typo_descender(),
            zo.us_win_ascent(),
            zo.us_win_descent()
        )
    );
    assert_eq!(font.maxp().unwrap().num_glyphs() as usize, chars.len() + 1);
    assert_eq!(font.post().unwrap().version().to_major_minor(), (3, 0));
    let tags: Vec<Tag> = font
        .table_directory
        .table_records()
        .iter()
        .map(|r| r.tag())
        .collect();
    let mut want: Vec<Tag> = [
        "OS/2", "cmap", "glyf", "head", "hhea", "hmtx", "loca", "maxp", "name", "post",
    ]
    .iter()
    .map(|t| Tag::new(t.as_bytes().try_into().unwrap()))
    .collect();
    want.sort();
    assert_eq!(tags, want);
}

#[test]
fn every_character_maps_to_a_glyph_with_ink_and_an_advance() {
    let (bytes, _, chars) = build();
    let font = FontRef::new(&bytes).unwrap();
    let cmap = font.cmap().unwrap();
    let hmtx = font.hmtx().unwrap();
    for &c in &chars {
        let g = cmap
            .map_codepoint(c as u32)
            .unwrap_or_else(|| panic!("{c:?} unmapped"));
        assert!(hmtx.advance(g).unwrap() > 0, "{c:?}");
    }
    assert!(cmap.map_codepoint('a' as u32).is_none());
    // Noto's em is 2048 and its emoji advance 2600: 1270 at 1000.
    let cake = cmap.map_codepoint('🎂' as u32).unwrap();
    assert_eq!(hmtx.advance(cake).unwrap(), 1270);
}

#[test]
fn the_same_input_gives_the_same_bytes() {
    assert!(build().0 == build().0);
}

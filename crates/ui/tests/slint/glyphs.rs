use golden::{Image, eq, golden};
use render::{E1003, Rect, Zones};
use ui::View;
use ui::fonts::{SANS, SERIF};

use crate::{page, show};

/// The page's rows as (y, height), all at x 40 and 1792 wide: 0 numerals, serif 800/187;
/// 1 serif 700/84, 2 serif 700/56, 3 serif 500/42, 4 serif 500/37, 5 sans 400/37, 6 sans 500/37,
/// 7 sans 700/37, 8 sans 400/33, 9 sans 500/33; 10 "€Ж日" in sans 500/37; 11 "Ŵ" in serif 500/42.
const ROWS: [(u16, u16); 12] = [
    (40, 280),
    (320, 130),
    (450, 90),
    (540, 70),
    (610, 60),
    (670, 60),
    (730, 60),
    (790, 60),
    (850, 56),
    (906, 56),
    (980, 60),
    (1050, 70),
];

fn row(p: &Image, k: usize) -> Image {
    p.crop(Rect::new(40, ROWS[k].0, 1792, ROWS[k].1))
}

pub fn only_our_two_families_are_known() -> Result<(), String> {
    let (_surface, _app) = show(View::Glyphs);
    eq(
        ui::fonts::families(),
        vec![SERIF.to_string(), SANS.to_string()], // sorted
    )
}

pub fn a_character_no_font_has_draws_nothing() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    eq(row(&page(&surface), 10).ink(), None)
}

pub fn a_character_one_family_lacks_comes_from_the_other() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    row(&page(&surface), 11)
        .ink()
        .map(|_| ())
        .ok_or("no fallback within our fonts".into())
}

pub fn text_is_antialiased() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    if row(&page(&surface), 5).greys() == 0 {
        return Err("no grey in a row of text".into());
    }
    let cut = Image::of(&surface.render(&Zones {
        pictures: &[],
        cut: &[E1003.screen()],
    }));
    eq(cut.is_black_and_white(), true)
}

pub fn the_three_sans_weights_differ() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    let p = page(&surface);
    let (regular, medium, bold) = (
        row(&p, 5).darkness(),
        row(&p, 6).darkness(),
        row(&p, 7).darkness(),
    );
    (0 < regular && regular < medium && medium < bold)
        .then_some(())
        .ok_or(format!("{regular} {medium} {bold}"))
}

pub fn each_size_is_drawn_at_its_own_size() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    let p = page(&surface);
    let h = |k| row(&p, k).ink().map_or(0, |r| r.h);
    (h(1) > h(2) && h(2) > h(3) && h(3) > h(4) && h(5) > h(8) && h(8) > 0)
        .then_some(())
        .ok_or("sizes".into())
}

pub fn the_numerals_are_drawn_large() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    let h = row(&page(&surface), 0).ink().map_or(0, |r| r.h);
    (h > 120)
        .then_some(())
        .ok_or(format!("numerals {h} px tall"))
}

pub fn glyphs_golden() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    golden!(page(&surface), "glyphs")
}

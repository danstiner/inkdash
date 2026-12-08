use golden::{Image, eq, golden};
use render::{E1003, Rect, Zones};
use ui::View;
use ui::fonts::{EMOJI, SANS, SERIF};

use crate::{page, show};

/// The page's rows as (y, height), all at x 40 and 1792 wide: 0 numerals, serif 700/180;
/// 1 serif 700/81, 2 serif 700/54, 3 serif 500/45, 4 sans 400/36, 5 sans 500/36, 6 sans 700/36,
/// 7 sans 500/32 (and, at x 700 on row 9's y, the sans composed-letter row, 56 px tall); 8 "€ Ж Ω" in sans 500/36; 9 the mixed words in serif 500/45. Below them,
/// sans 500/36 text for the zero-width space: at x 40, "Water\u{200b}ferns" y 1000, "Waterferns"
/// y 1060, the first again in a 150 px slot at y 1120; at x 700, "Water" y 1000 and "ferns" y 1060.
/// At y 1140, serif 700/81: "To" at x 400, and "T" with "o" after it at x 700. At y 1000, sans 500/36: "5+3" at x 1200 and "H" at x 1600.
const ROWS: [(u16, u16); 10] = [
    (40, 270),
    (315, 125),
    (445, 85),
    (535, 70),
    (610, 56),
    (670, 56),
    (730, 56),
    (790, 52),
    (846, 56),
    (906, 70),
];

/// Row `k`: the rows from the fourth on stop short of x 900, where the emoji lines begin.
fn row(p: &Image, k: usize) -> Image {
    let width = if (3..8).contains(&k) { 850 } else { 1792 };
    p.crop(Rect::new(40, ROWS[k].0, width, ROWS[k].1))
}

pub fn the_collection_is_built_once() -> Result<(), String> {
    let before = ui::fonts::builds();
    eq(ui::printable("Cr\u{e8}me"), "Cr\u{e8}me".to_string())?;
    eq(
        ['a', '\u{e8}', '\u{1f382}', '\u{e000}'].map(ui::fonts::covers),
        [true, true, true, false],
    )?;
    eq(ui::fonts::builds(), before)
}

pub fn only_our_families_are_known() -> Result<(), String> {
    let (_surface, _app) = show(View::Glyphs);
    eq(
        ui::fonts::families(),
        vec![EMOJI.to_string(), SERIF.to_string(), SANS.to_string()], // sorted
    )
}

pub fn a_character_no_font_has_draws_nothing() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    eq(
        page(&surface).crop(Rect::new(1700, 1060, 100, 56)).ink(),
        None,
    )
}

pub fn merged_symbols_and_letters_draw() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    let p = page(&surface);
    // "€ Ж Ω" is three marks.
    let line = row(&p, 8);
    let marks = line
        .ink()
        .map(|_| {
            let inked: Vec<bool> = (0..line.width)
                .map(|x| (0..line.height).any(|y| line.at(x, y) < 255))
                .collect();
            inked.split(|&i| !i).filter(|m| !m.is_empty()).count()
        })
        .ok_or("nothing drawn")?;
    eq(marks, 3)?;
    row(&p, 9)
        .ink()
        .map(|_| ())
        .ok_or("no merged letters in the serif".into())
}

pub fn composed_letters_draw_in_the_sans() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    let line = page(&surface).crop(Rect::new(700, 906, 1100, 56));
    let ink = line.ink().ok_or("nothing drawn")?;
    // Accents on capitals rise above the x-height, and ogoneks and commas hang below: all in the box.
    (ink.y >= 1 && ink.y + ink.h < 56)
        .then_some(())
        .ok_or(format!("ink y {}..{} in a box of 56", ink.y, ink.y + ink.h))
}

/// The ink width of the text at (x, y) on the page, from the pair of words at y 1120 and on.
fn width_at(p: &Image, x: u16, y: u16) -> Result<u16, String> {
    p.crop(Rect::new(x, y, 280, 56))
        .ink()
        .map(|r| r.w)
        .ok_or(format!("nothing at {x},{y}"))
}

/// Greek and Cyrillic text takes a character only the other family has from that family.
pub fn the_other_family_is_the_fallback_in_greek_and_cyrillic() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    let p = page(&surface);
    for (k, what) in [
        "sans, Greek",
        "sans, Cyrillic",
        "serif, Greek",
        "serif, Cyrillic",
    ]
    .iter()
    .enumerate()
    {
        let y = 1120 + 60 * k as u16;
        let (word, with) = (width_at(&p, 1200, y)?, width_at(&p, 1500, y)?);
        if with <= word + 10 {
            return Err(format!("{what}: word {word} px, with the symbol {with} px"));
        }
    }
    Ok(())
}

pub fn a_hair_space_is_narrower_than_a_space_and_not_nothing() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    let p = page(&surface);
    let w = |x| p.crop(Rect::new(x, 1060, 140, 56)).ink().map(|r| r.w);
    let (space, hair, none) = (w(1200), w(1350), w(1500));
    match (space, hair, none) {
        (Some(s), Some(h), Some(n)) if n < h && h < s => Ok(()),
        _ => Err(format!("space {space:?}, hair {hair:?}, none {none:?}")),
    }
}

/// Emoji with nothing around them: the page's lone ☀, ☀ with U+FE0F and 🎂, in the sans at x 900
/// and in the serif at x 1370, 70 px apart.
pub fn a_cake_and_a_sun_with_a_selector_draw_in_both_families() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    let p = page(&surface);
    for (family, x) in [("sans", 900), ("serif", 1370)] {
        for (what, k) in [("sun with U+FE0F", 1), ("cake", 2)] {
            let ink = p.crop(Rect::new(x + 70 * k, 703, 64, 56)).ink();
            // An emoji fills most of its 1.27 em box.
            match ink {
                Some(r) if r.w > 20 && r.h > 20 => {}
                other => return Err(format!("{family} {what}: ink {other:?}")),
            }
        }
    }
    Ok(())
}

pub fn text_is_antialiased() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    if row(&page(&surface), 4).greys() == 0 {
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
        row(&p, 4).darkness(),
        row(&p, 5).darkness(),
        row(&p, 6).darkness(),
    );
    (0 < regular && regular < medium && medium < bold)
        .then_some(())
        .ok_or(format!("{regular} {medium} {bold}"))
}

pub fn each_size_is_drawn_at_its_own_size() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    let p = page(&surface);
    let h = |k| row(&p, k).ink().map_or(0, |r| r.h);
    (h(1) > h(2) && h(2) > h(3) && h(5) > h(7) && h(7) > 0)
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

pub fn a_zero_width_space_draws_nothing() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    let p = page(&surface);
    let with = p
        .drawing(Rect::new(40, 1000, 600, 56))
        .ok_or("nothing drawn")?;
    eq(Some(with), p.drawing(Rect::new(40, 1060, 600, 56)))
}

pub fn a_zero_width_space_lets_a_line_break() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    let p = page(&surface);
    let slot = p.crop(Rect::new(40, 1120, 150, 150));
    let ink = slot.ink().ok_or("nothing drawn")?;
    // The first blank row below the first line's ink ends that line.
    let gap = (ink.y..ink.bottom())
        .find(|&y| (0..slot.width).all(|x| slot.at(x, y.into()) == 255))
        .ok_or("one line")?;
    let (w, h) = (slot.width as u16, slot.height as u16);
    let lines = (
        slot.drawing(Rect::new(0, 0, w, gap)),
        slot.drawing(Rect::new(0, gap, w, h - gap)),
    );
    let words = (
        p.drawing(Rect::new(700, 1000, 400, 56)),
        p.drawing(Rect::new(700, 1060, 400, 56)),
    );
    eq(lines, words)
}

pub fn the_plus_is_narrower_than_zens_own() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    let p = page(&surface);
    let cap = p
        .crop(Rect::new(1600, 1000, 100, 56))
        .ink()
        .ok_or("no H")?
        .h;
    // "5+3" is three marks with blank columns between; the plus is the middle one.
    let line = p.crop(Rect::new(1200, 1000, 300, 56));
    let inked: Vec<bool> = (0..line.width)
        .map(|x| (0..line.height).any(|y| line.at(x, y) < 255))
        .collect();
    let marks: Vec<usize> = inked
        .split(|&i| !i)
        .map(<[bool]>::len)
        .filter(|&n| n > 0)
        .collect();
    let [_, plus, _] = marks[..] else {
        return Err(format!("marks {marks:?}, not three"));
    };
    // Zen's own plus was about 0.95 of the cap height wide.
    (plus as f32 / (cap as f32) < 0.75)
        .then_some(())
        .ok_or(format!("plus {plus} px wide, cap {cap} px"))
}

pub fn shippori_kerns_to() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    let p = page(&surface);
    let width = |x| {
        p.crop(Rect::new(x, 1140, 300, 125))
            .ink()
            .map(|r| r.w)
            .ok_or("nothing drawn")
    };
    let (kerned, apart) = (width(400)?, width(700)?);
    // 60/1000 of 81 px is 5 px.
    (kerned + 3 <= apart)
        .then_some(())
        .ok_or(format!("\"To\" {kerned} px, T and o apart {apart} px"))
}

pub fn glyphs_golden() -> Result<(), String> {
    let (surface, _app) = show(View::Glyphs);
    golden!(page(&surface), "glyphs")
}

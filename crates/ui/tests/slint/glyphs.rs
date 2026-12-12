use golden::{Image, eq, golden};
use render::{E1003, Rect, Zones};
use ui::View;
use ui::fonts::{EMOJI, SANS, SERIF};

use crate::{page, show};

/// The page's style rows as (x, y, width, height), each in its own style, all at x 32: 0 Display, the
/// numerals (serif 700, 192); 1 Headline (serif 700, 85); 2 Title (serif 700, 54); 3 Body Large
/// (serif 500, 45); 4 Body Secondary (sans 400, 36); 5 Body (sans 500, 36); 6 Body Emphasized
/// (sans 700, 36); 7 Label (sans 500, 32). The names are at the right, from x 1436, which the
/// rows stop short of. Then 8 "€ † →" in sans 500/36 at x 32, y 728; 9 the mixed words in serif
/// 500/45 at x 344; and at x 968 the sans composed-letter row (56 px tall). Below them, sans
/// 500/36 text for the zero-width space: at x 32, "Water\u{200b}ferns" y 808, "Waterferns" y 864,
/// the first again in a 150 px slot at y 920; at x 344, "Water" y 808 and "ferns" y 864. At y 920,
/// serif 700/81: "To" at x 656, and "T" with "o" after it at x 968. At y 808, sans 500/36: "5+3" at
/// x 656 and "H" at x 968. The lines of text on the grid are 56 px apart.
const ROWS: [(u16, u16, u16, u16); 10] = [
    (32, 32, 1568, 180),
    (32, 212, 1404, 128),
    (32, 340, 1404, 80),
    (32, 420, 1404, 72),
    (32, 604, 1404, 56),
    (32, 492, 1404, 56),
    (32, 548, 1404, 56),
    (32, 660, 1404, 48),
    (32, 728, 280, 56),
    (344, 728, 600, 70),
];

/// Row `k`.
fn row(p: &Image, k: usize) -> Image {
    let (x, y, w, h) = ROWS[k];
    p.crop(Rect::new(x, y, w, h))
}

pub fn only_our_families_are_known() -> Result<(), String> {
    let (_surface, _app) = show(View::Type);
    eq(
        ui::fonts::families(),
        vec![EMOJI.to_string(), SERIF.to_string(), SANS.to_string()], // sorted
    )
}

pub fn a_character_no_font_has_draws_nothing() -> Result<(), String> {
    let (surface, _app) = show(View::Type);
    eq(
        page(&surface).crop(Rect::new(1436, 920, 100, 56)).ink(),
        None,
    )
}

pub fn merged_symbols_and_letters_draw() -> Result<(), String> {
    let (surface, _app) = show(View::Type);
    let p = page(&surface);
    // "€ † →" is three marks.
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
    let (surface, _app) = show(View::Type);
    let line = page(&surface).crop(Rect::new(968, 728, 872, 56));
    let ink = line.ink().ok_or("nothing drawn")?;
    // Accents on capitals rise above the x-height, and ogoneks and commas hang below: all in the box.
    (ink.y >= 1 && ink.y + ink.h < 56)
        .then_some(())
        .ok_or(format!("ink y {}..{} in a box of 56", ink.y, ink.y + ink.h))
}

/// The ink width of the text at (x, y) on the page, from the pairs of words at y 808 and 864.
fn width_at(p: &Image, x: u16, y: u16) -> Result<u16, String> {
    p.crop(Rect::new(x, y, 280, 56))
        .ink()
        .map(|r| r.w)
        .ok_or(format!("nothing at {x},{y}"))
}

/// Latin text takes a character only the other family has from that family.
pub fn the_other_family_is_the_fallback_in_latin() -> Result<(), String> {
    let (surface, _app) = show(View::Type);
    let p = page(&surface);
    for (k, what) in ["sans", "serif"].iter().enumerate() {
        let y = 808 + 56 * k as u16;
        let (word, with) = (width_at(&p, 1280, y)?, width_at(&p, 1592, y)?);
        if with <= word + 10 {
            return Err(format!("{what}: word {word} px, with the symbol {with} px"));
        }
    }
    Ok(())
}

pub fn greek_and_cyrillic_draw_nothing() -> Result<(), String> {
    let (surface, _app) = show(View::Type);
    eq(
        page(&surface).crop(Rect::new(1280, 920, 100, 56)).ink(),
        None,
    )
}

pub fn a_hair_space_is_narrower_than_a_space_and_not_nothing() -> Result<(), String> {
    let (surface, _app) = show(View::Type);
    let p = page(&surface);
    let w = |x| p.crop(Rect::new(x, 864, 140, 56)).ink().map(|r| r.w);
    let (space, hair, none) = (w(656), w(812), w(968));
    match (space, hair, none) {
        (Some(s), Some(h), Some(n)) if n < h && h < s => Ok(()),
        _ => Err(format!("space {space:?}, hair {hair:?}, none {none:?}")),
    }
}

/// Emoji with nothing around them: the page's lone ☀, ☀ with U+FE0F and 🎂, from x 1280, 156 px
/// apart, in the sans at y 1080 and in the serif at y 1136.
pub fn a_cake_and_a_sun_with_a_selector_draw_in_both_families() -> Result<(), String> {
    let (surface, _app) = show(View::Type);
    let p = page(&surface);
    for (family, y) in [("sans", 1080), ("serif", 1136)] {
        for (what, k) in [("sun with U+FE0F", 1), ("cake", 2)] {
            let ink = p.crop(Rect::new(1280 + 156 * k, y, 64, 56)).ink();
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
    let (surface, _app) = show(View::Type);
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
    let (surface, _app) = show(View::Type);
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
    let (surface, _app) = show(View::Type);
    let p = page(&surface);
    let h = |k| row(&p, k).ink().map_or(0, |r| r.h);
    (h(1) > h(2) && h(2) > h(3) && h(5) > h(7) && h(7) > 0)
        .then_some(())
        .ok_or("sizes".into())
}

pub fn the_numerals_are_drawn_large() -> Result<(), String> {
    let (surface, _app) = show(View::Type);
    let h = row(&page(&surface), 0).ink().map_or(0, |r| r.h);
    (h > 120)
        .then_some(())
        .ok_or(format!("numerals {h} px tall"))
}

pub fn a_zero_width_space_draws_nothing() -> Result<(), String> {
    let (surface, _app) = show(View::Type);
    let p = page(&surface);
    let with = p
        .drawing(Rect::new(32, 808, 280, 56))
        .ok_or("nothing drawn")?;
    eq(Some(with), p.drawing(Rect::new(32, 864, 280, 56)))
}

pub fn a_zero_width_space_lets_a_line_break() -> Result<(), String> {
    let (surface, _app) = show(View::Type);
    let p = page(&surface);
    let slot = p.crop(Rect::new(32, 920, 150, 150));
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
        p.drawing(Rect::new(344, 808, 300, 56)),
        p.drawing(Rect::new(344, 864, 300, 56)),
    );
    eq(lines, words)
}

pub fn the_plus_is_narrower_than_zens_own() -> Result<(), String> {
    let (surface, _app) = show(View::Type);
    let p = page(&surface);
    let cap = p.crop(Rect::new(968, 808, 100, 56)).ink().ok_or("no H")?.h;
    // "5+3" is three marks with blank columns between; the plus is the middle one.
    let line = p.crop(Rect::new(656, 808, 300, 56));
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
    let (surface, _app) = show(View::Type);
    let p = page(&surface);
    let width = |x| {
        p.crop(Rect::new(x, 920, 300, 125))
            .ink()
            .map(|r| r.w)
            .ok_or("nothing drawn")
    };
    let (kerned, apart) = (width(656)?, width(968)?);
    // 60/1000 of 81 px is 5 px.
    (kerned + 3 <= apart)
        .then_some(())
        .ok_or(format!("\"To\" {kerned} px, T and o apart {apart} px"))
}

pub fn type_golden() -> Result<(), String> {
    let (surface, _app) = show(View::Type);
    golden!(page(&surface), "type")
}

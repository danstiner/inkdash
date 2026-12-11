use golden::{eq, golden};
use render::{E1003, Rect};
use slint::{ComponentHandle, Model};
use ui::View;
use ui::fonts::FILES;

use crate::{MARGIN, SPAN, STEP, page, show};

pub fn the_tokens_are_for_this_panel() -> Result<(), String> {
    let (_surface, app) = show(View::Tokens);
    let s = app.global::<ui::Screen>();
    eq(
        (s.get_width(), s.get_height()),
        (E1003.width as f32, E1003.height as f32),
    )
}

pub fn the_grid_divides_the_screen_evenly() -> Result<(), String> {
    let (_surface, app) = show(View::Tokens);
    let (g, s) = (app.global::<ui::Grid>(), app.global::<ui::Screen>());
    let n = g.get_columns() as f32;
    eq(g.get_column().fract(), 0.0)?;
    eq(
        2.0 * g.get_margin() + n * g.get_column() + (n - 1.0) * g.get_gutter(),
        s.get_width(),
    )
}

pub fn the_grid_is_what_the_tests_assume() -> Result<(), String> {
    let (_surface, app) = show(View::Tokens);
    let g = app.global::<ui::Grid>();
    eq(
        (
            g.get_margin(),
            g.invoke_span(4),
            g.invoke_left(4) - g.get_margin(),
        ),
        (MARGIN as f32, SPAN as f32, STEP as f32),
    )
}

pub fn every_text_style_names_a_registered_font() -> Result<(), String> {
    let (_surface, app) = show(View::Tokens);
    let styles: Vec<ui::TextStyle> = app.global::<ui::Type>().get_all().iter().collect();
    if styles.is_empty() {
        return Err("no styles".into());
    }
    for s in styles {
        let on_board = FILES
            .iter()
            .any(|f| f.family == s.family.as_str() && f.weight as i32 == s.weight);
        if !on_board || s.size < 1.0 || s.size.fract() != 0.0 {
            return Err(format!(
                "{}: {} {} at {}",
                s.name, s.family, s.weight, s.size
            ));
        }
    }
    Ok(())
}

/// Column 3 starts at x 1280 and is 560 wide. The page draws the rule there at y 1260 and
/// the stroke at y 1316.
pub fn rules_are_exact_and_have_no_grey_edge() -> Result<(), String> {
    let (surface, _app) = show(View::Tokens);
    let p = page(&surface);
    let (rule, stroke) = (
        p.crop(Rect::new(MARGIN + 2 * STEP, 1240, SPAN, 40)),
        p.crop(Rect::new(MARGIN + 2 * STEP, 1296, SPAN, 40)),
    );
    eq(
        (rule.ink(), stroke.ink()),
        (
            Some(Rect::new(0, 20, SPAN, 2)),
            Some(Rect::new(0, 20, SPAN, 4)),
        ),
    )?;
    eq(
        (rule.is_black_and_white(), stroke.is_black_and_white()),
        (true, true),
    )
}

/// The unscaled ink of `chars` in a font file: the highest and lowest points (y up, in font
/// units), and the units per em.
fn extent(bytes: &[u8], chars: impl Iterator<Item = char>) -> (f32, f32, f32) {
    use skrifa::instance::{LocationRef, Size};
    use skrifa::{FontRef, MetadataProvider};
    let font = FontRef::new(bytes).unwrap();
    let (map, metrics) = (
        font.charmap(),
        font.glyph_metrics(Size::unscaled(), LocationRef::default()),
    );
    let (top, bottom) = chars
        .filter_map(|c| metrics.bounds(map.map(c)?))
        .fold((f32::MIN, f32::MAX), |(t, b), r| {
            (t.max(r.y_max), b.min(r.y_min))
        });
    (
        top,
        bottom,
        font.metrics(Size::unscaled(), LocationRef::default())
            .units_per_em as f32,
    )
}

/// How far, in font units, the ink of `chars` reaches left of the pen (the most negative left
/// bearing, as a positive number) and past the advance on the right, and the units per em.
fn sides(bytes: &[u8], chars: impl Iterator<Item = char>) -> (f32, f32, f32) {
    use skrifa::instance::{LocationRef, Size};
    use skrifa::{FontRef, MetadataProvider};
    let font = FontRef::new(bytes).unwrap();
    let (map, metrics) = (
        font.charmap(),
        font.glyph_metrics(Size::unscaled(), LocationRef::default()),
    );
    let (left, right) = chars
        .filter_map(|c| {
            let g = map.map(c)?;
            let b = metrics.bounds(g)?;
            Some((-b.x_min, b.x_max - metrics.advance_width(g)?))
        })
        .fold((f32::MIN, f32::MIN), |(l, r), (bl, br)| {
            (l.max(bl), r.max(br))
        });
    (
        left,
        right,
        font.metrics(Size::unscaled(), LocationRef::default())
            .units_per_em as f32,
    )
}

/// The ink a style may have above its box, in px, past the 1 px clear: the tallest glyph of
/// Shippori 700, an accented capital, reaches 0.4 px above Headline's. Every other box holds
/// its file's tallest and deepest glyph.
const OVERHANG: [(&str, f32); 1] = [("Headline", 1.0)];

/// What a time pattern can produce: digits, the colon and the full stop, the spaces some
/// locales use, and the `h` of French times.
const TIME: &str = "0123456789:. \u{202f}\u{a0}h";

/// The characters a style's ink is measured over, on all four sides: all its file maps, bar the
/// fraction slashes, which are drawn to reach into their neighbours' boxes and which no text
/// here uses. Display shows only the clock's time, so `TIME`.
fn ink_chars(style: &str) -> Vec<char> {
    if style == "Display" {
        return TIME.chars().collect();
    }
    (0..=0x10ffff)
        .filter_map(char::from_u32)
        .filter(|c| !matches!(c, '\u{2044}' | '\u{2215}'))
        .collect()
}

/// How far, in px, a style's ink reaches outside its box on the left and the right.
fn side_overhang(s: &ui::TextStyle) -> Result<(f32, f32), String> {
    let (left, right, upem) = sides(file_of(s)?.bytes, ink_chars(&s.name).into_iter());
    // Tracking comes after every glyph, the last one too: the box ends that much sooner.
    Ok((left * s.size / upem, right * s.size / upem - s.tracking))
}

/// The bleed the sides ask for, in px, rounded up to the 4 px grid the pipeline widens areas to.
fn bleed_wanted(styles: &[ui::TextStyle]) -> Result<u16, String> {
    let mut most = 0.0f32;
    for s in styles {
        let (l, r) = side_overhang(s)?;
        let over = OVERHANG.iter().find(|o| s.name == o.0).map_or(0.0, |o| o.1);
        most = most.max(l).max(r).max(over);
    }
    Ok((most.ceil() as u16).next_multiple_of(4))
}

/// Each style's sample must leave 1 px clear above and below, and so must the tallest and the
/// deepest glyph of its `ink_chars`, placed on the sample's baseline. The sides' ink and `OVERHANG`
/// may reach outside the box by no more than `ui::INK_BLEED`, which is the largest of them.
pub fn every_style_holds_its_ink() -> Result<(), String> {
    let (surface, app) = show(View::Fit);
    let p = page(&surface);
    let (g, t) = (app.global::<ui::Grid>(), app.global::<ui::Type>());
    let gap = app.global::<ui::Space>().get_xxl();
    let mut y = g.get_margin();
    for s in t.get_all().iter() {
        let h = s.box_height;
        let ink = p
            .crop(Rect::new(
                g.get_margin() as u16,
                y as u16,
                g.get_column() as u16 * 4,
                h as u16,
            ))
            .ink()
            .ok_or(format!("{}: blank", s.name))?;
        if ink.y < 1 || ink.y + ink.h + 1 > h as u16 {
            return Err(format!(
                "{}: ink y {}..{} in a box of {h}",
                s.name,
                ink.y,
                ink.y + ink.h
            ));
        }
        // The sample's lowest ink sits that far below the baseline, which puts the baseline in
        // the box; the file's extremes then hang from it.
        let file = FILES
            .iter()
            .find(|f| f.family == s.family.as_str() && f.weight as i32 == s.weight)
            .ok_or(format!("{}: no file", s.name))?;
        let sample = match s.name.as_str() {
            "Display" => "23",
            "Label" => "ÉGY",
            _ => "Égy",
        };
        let (_, sample_depth, upem) = extent(file.bytes, sample.chars());
        let scale = s.size / upem;
        let baseline = f32::from(ink.y + ink.h) + sample_depth * scale;
        let (top, bottom, _) = extent(file.bytes, ink_chars(&s.name).into_iter());
        let (tallest, deepest) = (baseline - top * scale, baseline - bottom * scale);
        let over = OVERHANG
            .iter()
            .find(|(name, _)| s.name == *name)
            .map_or(0.0, |o| o.1);
        let (left, right) = side_overhang(&s)?;
        if left.max(right).max(over) > f32::from(ui::INK_BLEED) {
            return Err(format!(
                "{}: ink reaches {left:.1} left, {right:.1} right, {over} up, past INK_BLEED",
                s.name
            ));
        }
        if tallest + over < 1.0 || deepest + 1.0 > h {
            return Err(format!(
                "{}: {} holds glyphs reaching {tallest:.1}..{deepest:.1} in a box of {h}",
                s.name, file.file
            ));
        }
        y += h + gap;
    }
    let styles: Vec<ui::TextStyle> = t.get_all().iter().collect();
    eq(ui::INK_BLEED, bleed_wanted(&styles)?)
}

/// The font file of a style.
fn file_of(s: &ui::TextStyle) -> Result<&'static ui::fonts::FontFile, String> {
    FILES
        .iter()
        .find(|f| f.family == s.family.as_str() && f.weight as i32 == s.weight)
        .ok_or(format!("{}: no file", s.name))
}

/// Each style's sample on `View::Fit`, its box top, and its baseline from the lowest ink plus
/// the sample's depth below the baseline in the font file.
fn fit_baselines() -> Result<Vec<(String, f32, f32, f32)>, String> {
    let (surface, app) = show(View::Fit);
    let p = page(&surface);
    let (g, t) = (app.global::<ui::Grid>(), app.global::<ui::Type>());
    let gap = app.global::<ui::Space>().get_xxl();
    let mut y = g.get_margin();
    let mut out = vec![];
    for s in t.get_all().iter() {
        let ink = p
            .crop(Rect::new(
                g.get_margin() as u16,
                y as u16,
                g.get_column() as u16 * 4,
                s.box_height as u16,
            ))
            .ink()
            .ok_or(format!("{}: blank", s.name))?;
        let sample = match s.name.as_str() {
            "Display" => "23",
            "Label" => "ÉGY",
            _ => "Égy",
        };
        let (_, depth, upem) = extent(file_of(&s)?.bytes, sample.chars());
        let baseline = f32::from(ink.y + ink.h) + depth * s.size / upem;
        out.push((s.name.to_string(), y, y + baseline, s.baseline));
        y += s.box_height + gap;
    }
    Ok(out)
}

/// A style's baseline token is the distance from its box top to its first baseline.
pub fn every_style_s_baseline_is_its_token() -> Result<(), String> {
    let off: Vec<_> = fit_baselines()?
        .into_iter()
        .map(|(name, top, base, token)| (name, base - top, token))
        .inspect(|(name, measured, token)| {
            println!("{name}: measured {measured:.2}, token {token}")
        })
        .filter(|(_, measured, token)| (measured - token).abs() > 1.0)
        .collect();
    eq(off, vec![])
}

/// Tracking is added after each glyph, so "23" is as many px narrower as the token says.
pub fn display_is_tracked_two_pixels_tighter() -> Result<(), String> {
    use skrifa::instance::{LocationRef, Size};
    use skrifa::{FontRef, MetadataProvider};
    let (surface, app) = show(View::Fit);
    let p = page(&surface);
    let (g, d) = (
        app.global::<ui::Grid>(),
        app.global::<ui::Type>().get_display(),
    );
    let ink = p
        .crop(Rect::new(
            g.get_margin() as u16,
            g.get_margin() as u16,
            g.get_column() as u16 * 4,
            d.box_height as u16,
        ))
        .ink()
        .ok_or("Display: blank")?;
    // Untracked, the ink runs from the 2's left edge to the 3's right edge, one advance apart.
    let font = FontRef::new(file_of(&d)?.bytes).unwrap();
    let (map, m) = (
        font.charmap(),
        font.glyph_metrics(Size::unscaled(), LocationRef::default()),
    );
    let (two, three) = (map.map('2').unwrap(), map.map('3').unwrap());
    let upem = font
        .metrics(Size::unscaled(), LocationRef::default())
        .units_per_em as f32;
    let untracked = (m.advance_width(two).unwrap() + m.bounds(three).unwrap().x_max
        - m.bounds(two).unwrap().x_min)
        * d.size
        / upem;
    println!("Display ink {} px, untracked {untracked:.2}", ink.w);
    if ((untracked - f32::from(ink.w)) - 2.0).abs() > 1.0 {
        return Err(format!("ink {} px against {untracked:.1} untracked", ink.w));
    }
    Ok(())
}

/// The tokens hold the relations their roles need.
pub fn tokens_keep_their_relations() -> Result<(), String> {
    let (_surface, app) = show(View::Tokens);
    let (sp, sz, g) = (
        app.global::<ui::Space>(),
        app.global::<ui::Size>(),
        app.global::<ui::Grid>(),
    );
    // Multiples of 8, so that every half is a multiple of 4 (the panel's columns); not the
    // hairlines and outlines (set by looks, not the grid), the checkbox square (as tall as body
    // text) and its tick (derived from the square), Grid.column (derived from margin and
    // gutter) and the two heights derived from the card row, which only x and width constrain.
    let grid = [
        ("Space.xs", sp.get_xs()),
        ("Space.s", sp.get_s()),
        ("Space.m", sp.get_m()),
        ("Space.l", sp.get_l()),
        ("Space.xl", sp.get_xl()),
        ("Space.xxl", sp.get_xxl()),
        ("Size.touch", sz.get_touch()),
        ("Size.control", sz.get_control()),
        ("Size.tap-row", sz.get_tap_row()),
        ("Size.row", sz.get_row()),
        ("Size.lead", sz.get_lead()),
        ("Size.circle", sz.get_circle()),
        ("Size.icon", sz.get_icon()),
        ("Size.header", sz.get_header()),
        ("Size.pager-number", sz.get_pager_number()),
        ("Grid.margin", g.get_margin()),
        ("Grid.gutter", g.get_gutter()),
        ("Grid.bottom-height", g.get_bottom_height()),
        ("Grid.block-gap", g.get_block_gap()),
        ("Grid.top-y", g.get_top_y()),
        ("Grid.top-height", g.get_top_height()),
        ("Grid.middle-y", g.get_middle_y()),
    ];
    let off: Vec<_> = grid.iter().filter(|(_, v)| v % 8.0 != 0.0).collect();
    if !off.is_empty() {
        return Err(format!("off the 8 px grid: {off:?}"));
    }
    let off: Vec<_> = [
        ("Grid.column", g.get_column()),
        ("Grid.bottom-y", g.get_bottom_y()),
        ("Grid.middle-height", g.get_middle_height()),
    ]
    .into_iter()
    .filter(|(_, v)| v % 4.0 != 0.0)
    .collect();
    if !off.is_empty() {
        return Err(format!("off the 4 px grid: {off:?}"));
    }
    let (touch, control, circle) = (sz.get_touch(), sz.get_control(), sz.get_circle());
    let headline = app.global::<ui::Type>().get_headline().box_height;
    eq(
        [
            ("control >= touch", control >= touch),
            ("circle <= control", circle <= control),
            ("circle >= touch", circle >= touch),
            ("tap-row >= touch", sz.get_tap_row() >= touch),
            ("box <= tap-row", sz.get_box() <= sz.get_tap_row()),
            ("block-gap == gutter", g.get_block_gap() == g.get_gutter()),
            ("header >= Headline", sz.get_header() >= headline),
            (
                "lead fits 00:00",
                sz.get_lead() >= app.get_lead_text_width(),
            ),
            (
                "pager-number fits 12 / 12",
                sz.get_pager_number() >= app.get_pager_text_width(),
            ),
        ]
        .into_iter()
        .filter(|(_, ok)| !ok)
        .collect::<Vec<_>>(),
        vec![],
    )
}

pub fn tokens_golden() -> Result<(), String> {
    let (surface, _app) = show(View::Tokens);
    golden!(page(&surface), "tokens")
}

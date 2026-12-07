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

/// Column 3 starts at x 1284 and is 552 wide. The page draws the rule there at y 1260 and
/// the stroke at y 1314.
pub fn rules_are_exact_and_have_no_grey_edge() -> Result<(), String> {
    let (surface, _app) = show(View::Tokens);
    let p = page(&surface);
    let (rule, stroke) = (
        p.crop(Rect::new(MARGIN + 2 * STEP, 1240, SPAN, 40)),
        p.crop(Rect::new(MARGIN + 2 * STEP, 1294, SPAN, 40)),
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

/// Slint clips text to its element. Each style's sample must leave 1 px clear above and below.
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
        y += h + gap;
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
    // Multiples of 9, except the hairlines and outlines (set by looks, not the grid), the
    // checkbox square (as tall as body text) and its tick (derived from the square), and
    // Grid.column (derived from margin and gutter).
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
    ];
    let off: Vec<_> = grid.iter().filter(|(_, v)| v % 9.0 != 0.0).collect();
    if !off.is_empty() {
        return Err(format!("off the 9 px grid: {off:?}"));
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

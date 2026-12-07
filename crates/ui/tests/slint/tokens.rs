use golden::{eq, golden};
use render::{E1003, Rect};
use slint::{ComponentHandle, Model};
use ui::View;
use ui::fonts::FILES;

use crate::{page, show};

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

/// Column 3 starts at x 1269 and is 558 wide. The page draws the rule there at y 1251 and
/// the stroke at y 1305.
pub fn rules_are_exact_and_have_no_grey_edge() -> Result<(), String> {
    let (surface, _app) = show(View::Tokens);
    let p = page(&surface);
    let (rule, stroke) = (
        p.crop(Rect::new(1269, 1231, 558, 40)),
        p.crop(Rect::new(1269, 1285, 558, 40)),
    );
    eq(
        (rule.ink(), stroke.ink()),
        (
            Some(Rect::new(0, 20, 558, 2)),
            Some(Rect::new(0, 20, 558, 4)),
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

pub fn tokens_golden() -> Result<(), String> {
    let (surface, _app) = show(View::Tokens);
    golden!(page(&surface), "tokens")
}

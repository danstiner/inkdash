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

/// Column 3 starts at x 1272 and is 560 wide. The page draws the rule there at y 1260 and
/// the stroke at y 1312.
pub fn rules_are_exact_and_have_no_grey_edge() -> Result<(), String> {
    let (surface, _app) = show(View::Tokens);
    let p = page(&surface);
    let (rule, stroke) = (
        p.crop(Rect::new(1272, 1240, 560, 40)),
        p.crop(Rect::new(1272, 1292, 560, 40)),
    );
    eq(
        (rule.ink(), stroke.ink()),
        (
            Some(Rect::new(0, 20, 560, 2)),
            Some(Rect::new(0, 20, 560, 4)),
        ),
    )?;
    eq(
        (rule.is_black_and_white(), stroke.is_black_and_white()),
        (true, true),
    )
}

pub fn tokens_golden() -> Result<(), String> {
    let (surface, _app) = show(View::Tokens);
    golden!(page(&surface), "tokens")
}

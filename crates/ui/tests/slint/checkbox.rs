use golden::eq;
use render::Rect;
use ui::View;

use crate::{
    MARGIN, Press, SPAN, cell, centre, cut_look, filled, ink_inside, page, pressed, show, sized,
    tap_last, taps_of,
};

/// The controls page's To do card has rows from y 304, 72 apart: 0 unchecked, 1 checked, 2 a
/// long task with a detail. "+3 more" is under them.
pub fn row(k: u16) -> Rect {
    Rect::new(656, 304 + 72 * k, SPAN, 72)
}

/// The box in a 72-px row, and the box without its outline.
const BOX: Rect = Rect::new(0, 18, 36, 36);
const INSIDE: Rect = Rect::new(4, 22, 28, 28);

/// Under a cut zone the text is black and white too, so the press is compared with the row
/// drawn the same way, not pressed: only the box differs.
fn only_the_box_changes(press: &Press, k: u16) -> Result<(), String> {
    let calm = cut_look(View::Controls, row(k));
    eq(
        press.look.changed_from(&calm).is_some_and(|c| BOX.holds(c)),
        true,
    )
}

pub fn pressed_checkbox() -> Result<(), String> {
    let press = pressed(View::Controls, "checkbox", centre(row(0)), row(0))?;
    only_the_box_changes(&press, 0)?;
    // The box turns solid ink.
    eq(press.look.crop(BOX).darkness(), 36 * 36 * 255)
}

pub fn pressed_checkbox_checked() -> Result<(), String> {
    let press = pressed(View::Controls, "checkbox-checked", centre(row(1)), row(1))?;
    only_the_box_changes(&press, 1)?;
    // The tick stays, in paper.
    filled(&press, INSIDE)
}

pub fn the_whole_row_takes_the_press() -> Result<(), String> {
    let (surface, app) = show(View::Controls);
    let taps = taps_of(&app);
    tap_last(&surface, row(0));
    eq(taps.borrow().clone(), vec!["checkbox".to_string()])
}

pub fn the_box_is_smaller_than_the_row() -> Result<(), String> {
    let (surface, _app) = show(View::Controls);
    // The unchecked row's left end; its text starts at x 84.
    let left = page(&surface).crop(Rect::new(row(0).x, row(0).y, 45, 72));
    eq((left.ink(), left.is_black_and_white()), (Some(BOX), true))
}

/// View::SizedCheckbox at 560 x 72, its three rows `enabled` and `pending` as given.
fn state(enabled: bool, pending: bool) -> (render::Surface, ui::App) {
    let (surface, app) = sized(View::SizedCheckbox, (SPAN, 72));
    app.set_probe_enabled(enabled);
    app.set_probe_pending(pending);
    (surface, app)
}

/// A disabled or pending row takes no press, and a pending one looks as a normal one does.
pub fn disabled_and_pending_rows_ignore_presses() -> Result<(), String> {
    let normal = page(&state(true, false).0);
    for (enabled, pending) in [(false, false), (true, true)] {
        let (surface, app) = state(enabled, pending);
        let (taps, before) = (taps_of(&app), page(&surface));
        for k in 0..3 {
            let at = centre(cell((SPAN, 72), k));
            surface.press(at.0, at.1);
            eq(&page(&surface), &before)?;
            surface.release(at.0, at.1);
        }
        eq(taps.borrow().len(), 0)?;
        if pending {
            eq(&before, &normal)?;
        }
    }
    Ok(())
}

pub fn a_long_task_stays_in_its_row() -> Result<(), String> {
    let (surface, _app) = show(View::Controls);
    let p = page(&surface);
    // The gutter beside the rows and the "+3 more" line under them.
    eq(
        p.crop(Rect::new(row(0).right(), row(0).y, 64, 3 * 72 + 56))
            .ink(),
        None,
    )?;
    p.crop(Rect::new(row(2).right() - 162, row(2).y, 162, 72))
        .ink()
        .map(|_| ())
        .ok_or("the detail is gone".into())
}

/// Box 0 of View::SizedCheckbox is an unchecked row with a long task and a detail; box 1 a
/// checked row; box 2 a long task with no detail, which elides at the row's right edge.
pub fn a_checkbox_row_fits_any_size() -> Result<(), String> {
    for size in [(270, 72), (SPAN, 72), (954, 216)] {
        let (surface, app) = sized(View::SizedCheckbox, size);
        let (taps, p) = (taps_of(&app), page(&surface));
        for k in 0..3 {
            let b = cell(size, k);
            let ink = ink_inside(&p, b)?;
            // The box at the left; the detail at the right, or for a task with none, the
            // elision within 36 px of the edge.
            let reach = [4, 0, 36][usize::from(k)];
            eq((ink.x, k == 1 || ink.right() + reach >= b.w), (0, true))?;
            tap_last(&surface, b);
        }
        // The box, centred in any height.
        let left = p.crop(Rect::new(MARGIN, MARGIN, 45, size.1));
        eq(left.ink(), Some(Rect::new(0, (size.1 - 36) / 2, 36, 36)))?;
        eq(taps.borrow().len(), 3)?;
    }
    // Less than the minimum.
    let (surface, app) = sized(View::SizedCheckbox, (36, 36));
    let taps = taps_of(&app);
    tap_last(&surface, Rect::new(MARGIN, MARGIN, 72, 72));
    eq(taps.borrow().len(), 1)
}

/// The tick is centred in the box inside its outline.
pub fn the_tick_is_centred_in_its_box() -> Result<(), String> {
    let (surface, _app) = show(View::Controls);
    let r = row(1);
    let inside = Rect::new(r.x + INSIDE.x, r.y + INSIDE.y, INSIDE.w, INSIDE.h);
    let tick = page(&surface).crop(inside).ink().ok_or("no tick")?;
    // Twice the tick's centre, against twice the interior's, give or take 2 px.
    let (cx, cy) = (2 * tick.x + tick.w, 2 * tick.y + tick.h);
    if cx.abs_diff(INSIDE.w) > 4 || cy.abs_diff(INSIDE.h) > 4 {
        return Err(format!("the tick is off centre, at {tick:?}"));
    }
    Ok(())
}

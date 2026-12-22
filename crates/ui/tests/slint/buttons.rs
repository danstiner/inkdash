use golden::{Image, eq};
use render::Rect;
use ui::View;

use crate::{
    MARGIN, cell, centre, cut_look, filled, ink_inside, page, pressed, show, sized, tap_last,
    taps_of, whole,
};

/// The controls page's buttons, each button's hit area: the minus, the two lights' circles (off
/// below on), and the text button.
pub const BUTTONS: [(&str, Rect); 4] = [
    ("minus", Rect::new(4, 1204, 112, 112)),
    ("circle", Rect::new(1740, 416, 112, 112)),
    ("circle-on", Rect::new(1740, 304, 112, 112)),
    ("text", Rect::new(1280, 544, 560, 112)),
];

/// The hit areas of the Disabled and Pending tiles' circles: a bare bulb, and a ringed one.
const DISABLED: Rect = Rect::new(488, 1204, 112, 112);
const PENDING: Rect = Rect::new(956, 1204, 112, 112);

/// The order of the sized buttons' taps.
const ORDER: [&str; 4] = ["icon", "circle", "circle-on", "text"];

/// The size View::SizedButtons has its boxes in for the state tests: the text button's label is
/// wider than the box, so a button's whole row is looked at.
const STATE_SIZE: (u16, u16) = (560, 112);

fn button(name: &str) -> Rect {
    BUTTONS.iter().find(|b| b.0 == name).unwrap().1
}

pub fn pressed_icon() -> Result<(), String> {
    let r = button("minus");
    let press = pressed(View::Controls, "minus", centre(r), r)?;
    eq(press.changed, r)?;
    filled(&press, whole(r))
}

pub fn pressed_text() -> Result<(), String> {
    let r = button("text");
    let press = pressed(View::Controls, "text", centre(r), r)?;
    // Inside the outline.
    filled(&press, Rect::new(4, 4, r.w - 8, r.h - 8))
}

/// Both circles show the bulb, so a pressed circle is the other one. Its corner stays paper.
fn pressed_circle_as(name: &str, other: &str) -> Result<(), String> {
    let r = button(name);
    let press = pressed(View::Controls, name, centre(r), r)?;
    eq(
        (press.look.grey[0], &press.look),
        (255, &cut_look(View::Controls, button(other))),
    )
}

pub fn pressed_circles() -> Result<(), String> {
    pressed_circle_as("circle", "circle-on").map_err(|e| format!("circle: {e}"))?;
    pressed_circle_as("circle-on", "circle").map_err(|e| format!("circle-on: {e}"))
}

/// View::SizedButtons at `STATE_SIZE`, its four buttons `enabled` and `pending` as given.
fn state(enabled: bool, pending: bool) -> (render::Surface, ui::App) {
    let (surface, app) = sized(View::SizedButtons, STATE_SIZE);
    app.set_probe_enabled(enabled);
    app.set_probe_pending(pending);
    (surface, app)
}

/// A press on each of `boxes` changes nothing and fires nothing.
fn ignore_presses(surface: &render::Surface, app: &ui::App, boxes: &[Rect]) -> Result<(), String> {
    let (taps, before) = (taps_of(app), page(surface));
    for r in boxes {
        let at = centre(*r);
        surface.press(at.0, at.1);
        eq(&page(surface), &before)?;
        surface.release(at.0, at.1);
    }
    eq(taps.borrow().len(), 0)
}

/// The page's Disabled and Pending tiles, then each of the four kinds of button in both states.
pub fn disabled_and_pending_buttons_ignore_presses() -> Result<(), String> {
    let (surface, app) = show(View::Controls);
    ignore_presses(&surface, &app, &[DISABLED, PENDING])?;
    for (enabled, pending) in [(false, false), (true, true)] {
        let (surface, app) = state(enabled, pending);
        let boxes: Vec<Rect> = (0..4).map(|k| cell(STATE_SIZE, k)).collect();
        ignore_presses(&surface, &app, &boxes)?;
    }
    Ok(())
}

pub fn a_disabled_button_loses_its_outline() -> Result<(), String> {
    // The Disabled tile: a bulb alone.
    let (surface, _app) = show(View::Controls);
    let bulb = page(&surface).crop(DISABLED).ink().ok_or("no bulb left")?;
    eq(bulb.w <= 56 && bulb.h <= 56, true)?;
    // The fixture's four, against the same four enabled; the label is wider than its box.
    let row = |p: &Image, k| {
        let b = cell(STATE_SIZE, k);
        p.crop(Rect::new(b.x, b.y, p.width as u16 - b.x, b.h)).ink()
    };
    let (enabled, disabled) = (state(true, false), state(false, false));
    let (on, off) = (page(&enabled.0), page(&disabled.0));
    // A bare icon is not drawn.
    eq((row(&on, 0).is_some(), row(&off, 0)), (true, None))?;
    for k in [1, 2] {
        let ink = row(&off, k).ok_or("no icon left")?;
        if ink.w > 56 || ink.h > 56 {
            return Err(format!("circle {k}: more than its icon is drawn"));
        }
    }
    // The outline is gone, and the label with it narrower.
    let (text_on, text_off) = (row(&on, 3).ok_or("no button")?, row(&off, 3));
    let text_off = text_off.ok_or("no text left")?;
    eq(text_off.w < text_on.w, true)
}

pub fn a_pending_button_looks_like_its_state() -> Result<(), String> {
    // The Pending tile's circle is the lights' circle.
    let (surface, _app) = show(View::Controls);
    let p = page(&surface);
    eq(p.crop(PENDING), p.crop(button("circle")))?;
    let (normal, pending) = (state(true, false), state(true, true));
    let (normal, pending) = (page(&normal.0), page(&pending.0));
    for k in 0..4 {
        let b = cell(STATE_SIZE, k);
        let row = Rect::new(b.x, b.y, normal.width as u16 - b.x, b.h);
        eq(pending.crop(row), normal.crop(row))?;
    }
    Ok(())
}

/// The text button in box `b` is never narrower than its label: it starts at the box, is as
/// tall, at least as wide, and has paper between its outline and its label.
fn text_button_keeps_its_label(p: &Image, b: Rect) -> Result<(), String> {
    let row = Rect::new(b.x - 9, b.y - 9, p.width as u16 - b.x + 9, b.h + 18);
    let outline = p.crop(row).ink().ok_or("no button")?;
    eq((outline.x, outline.y, outline.h), (9, 9, b.h))?;
    if outline.w < b.w {
        return Err(format!("the button {outline:?} is narrower than {b:?}"));
    }
    // The label is centred, 16 px (Space.s) or more from each side of the outline.
    let label = p
        .crop(Rect::new(b.x + 4, b.y + 4, outline.w - 8, b.h - 8))
        .ink()
        .ok_or("no label")?;
    let (left, right) = (label.x, outline.w - 8 - label.right());
    // This label has no descenders, so its ink may be 5 px off the centre.
    let (top, bottom) = (label.y, b.h - 8 - label.bottom());
    if left < 16 || right < 16 || top.abs_diff(bottom) > 10 {
        return Err(format!("the label is off centre: {label:?} in {outline:?}"));
    }
    Ok(())
}

/// Boxes 0 to 3 of View::SizedButtons: the icon button, the circle, the circle on, and a text
/// button whose label is too long for the narrowest box: it grows to its label's width.
pub fn buttons_fit_any_size() -> Result<(), String> {
    for size in [(112, 112), (224, 112), (404, 224)] {
        let (surface, app) = sized(View::SizedButtons, size);
        let (taps, p) = (taps_of(&app), page(&surface));
        for k in 0..4 {
            let b = cell(size, k);
            if k == 3 {
                text_button_keeps_its_label(&p, b)?;
                tap_last(&surface, b);
                continue;
            }
            let ink = ink_inside(&p, b)?;
            match k {
                // The plus is centred.
                0 => eq((ink.x + ink.right(), ink.y + ink.bottom()), (b.w, b.h))?,
                // The circle keeps its size.
                1 | 2 => {
                    eq(ink, Rect::new((b.w - 88) / 2, (b.h - 88) / 2, 88, 88))?;
                    // The bulb is centred in the circle: ink on paper, or paper on ink.
                    let inside = Rect::new(b.x + (b.w - 56) / 2, b.y + (b.h - 56) / 2, 56, 56);
                    let mut area = p.crop(inside);
                    if k == 2 {
                        area.grey = area.grey.iter().map(|g| 255 - g).collect();
                    }
                    let bulb = area.ink().ok_or("no bulb")?;
                    let (cx, cy) = (2 * bulb.x + bulb.w, 2 * bulb.y + bulb.h);
                    if cx.abs_diff(56) > 2 || cy.abs_diff(56) > 2 {
                        return Err(format!("circle {k}: the bulb is off centre, at {bulb:?}"));
                    }
                }
                _ => {}
            }
            tap_last(&surface, b);
        }
        // Each whole box takes the press.
        eq(
            taps.borrow().iter().map(String::as_str).collect::<Vec<_>>(),
            ORDER.to_vec(),
        )?;
    }
    Ok(())
}

/// Offered less than the touch minimum (72 px), a button keeps it: the press at the far corner
/// of a 72-px square lands.
pub fn a_small_button_keeps_the_touch_minimum() -> Result<(), String> {
    let (surface, app) = sized(View::SizedButtons, (36, 36));
    let taps = taps_of(&app);
    for k in 0..4 {
        tap_last(&surface, Rect::new(MARGIN, cell((36, 36), k).y, 72, 72));
    }
    eq(
        taps.borrow().iter().map(String::as_str).collect::<Vec<_>>(),
        ORDER.to_vec(),
    )
}

/// Offered 72, the circle is 72 across, inside its box, with its icon centred and whole.
pub fn a_small_circle_shrinks_to_its_box() -> Result<(), String> {
    let size = (72, 72);
    let (surface, _app) = sized(View::SizedButtons, size);
    let (p, b) = (page(&surface), cell(size, 1));
    eq(ink_inside(&p, b)?, whole(b))?;
    let inside = Rect::new(b.x + 8, b.y + 8, 56, 56);
    let bulb = p.crop(inside).ink().ok_or("no bulb")?;
    let (cx, cy) = (2 * bulb.x + bulb.w, 2 * bulb.y + bulb.h);
    if cx.abs_diff(56) > 2 || cy.abs_diff(56) > 2 {
        return Err(format!("the bulb is off centre, at {bulb:?}"));
    }
    Ok(())
}

/// A text button squeezed to its minimum width keeps its whole label: the label ink is as wide
/// as in a box wide enough for it. The label is box 3 of View::SizedButtons.
pub fn a_text_button_keeps_its_label() -> Result<(), String> {
    let label = |w: u16| -> Result<Rect, String> {
        let (surface, _app) = sized(View::SizedButtons, (w, 112));
        let (p, b) = (page(&surface), cell((w, 112), 3));
        let row = Rect::new(b.x - 9, b.y, p.width as u16 - b.x, b.h);
        let outline = p.crop(row).ink().ok_or("no button")?;
        let inner = Rect::new(b.x + 13, b.y + 4, outline.w - 17, b.h - 8);
        p.crop(inner).ink().ok_or("no label".to_string())
    };
    let (squeezed, roomy) = (label(112)?, label(1500)?);
    eq((squeezed.w, squeezed.h), (roomy.w, roomy.h))
}

use golden::{eq, golden};
use render::Rect;
use ui::View;

use crate::{
    cell, centre, cut_look, filled, ink_inside, page, pressed, show, sized, tap_last, taps_of,
    whole,
};

/// The page has three columns, 612 apart: normal, disabled, pending. Each button's hit area:
const BUTTONS: [(&str, Rect); 4] = [
    ("icon", Rect::new(45, 153, 108, 108)),
    ("circle", Rect::new(171, 153, 108, 108)),
    ("circle-on", Rect::new(297, 153, 108, 108)),
    ("text", Rect::new(45, 279, 558, 108)),
];

fn button(name: &str) -> Rect {
    BUTTONS.iter().find(|b| b.0 == name).unwrap().1
}

fn moved(r: Rect, dx: u16) -> Rect {
    Rect::new(r.x + dx, r.y, r.w, r.h)
}

pub fn pressed_icon() -> Result<(), String> {
    let r = button("icon");
    let press = pressed(View::Buttons, "icon", centre(r), r)?;
    eq(press.changed, r)?;
    filled(&press, whole(r))
}

pub fn pressed_text() -> Result<(), String> {
    let r = button("text");
    let press = pressed(View::Buttons, "text", centre(r), r)?;
    // Inside the outline.
    filled(&press, Rect::new(4, 4, r.w - 8, r.h - 8))
}

/// Both circles show the bulb, so a pressed circle is the other one. Its corner stays paper.
fn pressed_circle_as(name: &str, other: &str) -> Result<(), String> {
    let r = button(name);
    let press = pressed(View::Buttons, name, centre(r), r)?;
    eq(
        (press.look.grey[0], &press.look),
        (255, &cut_look(View::Buttons, button(other))),
    )
}

pub fn pressed_circle() -> Result<(), String> {
    pressed_circle_as("circle", "circle-on")
}

pub fn pressed_circle_on() -> Result<(), String> {
    pressed_circle_as("circle-on", "circle")
}

pub fn disabled_and_pending_buttons_ignore_presses() -> Result<(), String> {
    let (surface, app) = show(View::Buttons);
    let (taps, before) = (taps_of(&app), page(&surface));
    for dx in [612, 1224] {
        for (_, r) in BUTTONS {
            let at = centre(moved(r, dx));
            surface.press(at.0, at.1);
            eq(&page(&surface), &before)?;
            surface.release(at.0, at.1);
        }
    }
    eq(taps.borrow().len(), 0)
}

pub fn a_disabled_button_loses_its_outline() -> Result<(), String> {
    let (surface, _app) = show(View::Buttons);
    let p = page(&surface);
    // A bare icon is not drawn.
    eq(p.crop(moved(button("icon"), 612)).ink(), None)?;
    for name in ["circle", "circle-on"] {
        let ink = p
            .crop(moved(button(name), 612))
            .ink()
            .ok_or("no icon left")?;
        if ink.w > 54 || ink.h > 54 {
            return Err(format!("{name}: more than its icon is drawn"));
        }
    }
    let text = p
        .crop(moved(button("text"), 612))
        .ink()
        .ok_or("no text left")?;
    // The 558-wide outline is gone.
    eq(text.w < 400, true)
}

pub fn a_pending_button_looks_like_its_state() -> Result<(), String> {
    let (surface, _app) = show(View::Buttons);
    let p = page(&surface);
    for (_, r) in BUTTONS {
        eq(p.crop(moved(r, 1224)), p.crop(r))?;
    }
    Ok(())
}

/// Boxes 0 to 3 of View::SizedButtons: the icon button, the circle, the circle on, and a text
/// button whose label is too long for the narrowest box.
pub fn buttons_fit_any_size() -> Result<(), String> {
    for size in [(108, 108), (216, 108), (396, 216)] {
        let (surface, app) = sized(View::SizedButtons, size);
        let (taps, p) = (taps_of(&app), page(&surface));
        for k in 0..4 {
            let b = cell(size, k);
            let ink = ink_inside(&p, b)?;
            match k {
                // The plus is centred.
                0 => eq((ink.x + ink.right(), ink.y + ink.bottom()), (b.w, b.h))?,
                // The circle keeps its size.
                1 | 2 => eq(ink, Rect::new((b.w - 90) / 2, (b.h - 90) / 2, 90, 90))?,
                _ => {
                    // The outline is the box.
                    eq(ink, whole(b))?;
                    // The label elides: 9 px inside each end of the outline is paper, and
                    // there is text between.
                    for x in [b.x + 4, b.right() - 13] {
                        eq(p.crop(Rect::new(x, b.y + 4, 9, b.h - 8)).ink(), None)?;
                    }
                    p.crop(Rect::new(b.x + 13, b.y + 4, b.w - 26, b.h - 8))
                        .ink()
                        .ok_or("no label")?;
                }
            }
            tap_last(&surface, b);
        }
        // Each whole box takes the press.
        eq(taps.borrow().len(), 4)?;
    }
    Ok(())
}

/// Offered less than the touch minimum, a button keeps it.
pub fn a_small_button_keeps_the_touch_minimum() -> Result<(), String> {
    let (surface, app) = sized(View::SizedButtons, (54, 54));
    let taps = taps_of(&app);
    for k in 0..4 {
        tap_last(&surface, Rect::new(45, cell((54, 54), k).y, 108, 108));
    }
    eq(taps.borrow().len(), 4)
}

pub fn buttons_golden() -> Result<(), String> {
    let (surface, _app) = show(View::Buttons);
    golden!(page(&surface), "buttons")
}

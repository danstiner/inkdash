use golden::{Image, eq, golden};
use render::Rect;
use ui::View;

use crate::{
    MARGIN, SPAN, STEP, cell, centre, cut_look, filled, ink_inside, page, pressed, show, sized,
    tap_last, taps_of, whole,
};

/// The page has three columns, 624 apart: normal, disabled, pending. Each button's hit area:
pub const BUTTONS: [(&str, Rect); 4] = [
    ("icon", Rect::new(MARGIN, 144, 112, 112)),
    ("circle", Rect::new(MARGIN + 128, 144, 112, 112)),
    ("circle-on", Rect::new(MARGIN + 256, 144, 112, 112)),
    ("text", Rect::new(MARGIN, 272, SPAN, 112)),
];

/// The order of the sized buttons' taps.
const ORDER: [&str; 4] = ["icon", "circle", "circle-on", "text"];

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
    for dx in [STEP, 2 * STEP] {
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
    eq(p.crop(moved(button("icon"), STEP)).ink(), None)?;
    for name in ["circle", "circle-on"] {
        let ink = p
            .crop(moved(button(name), STEP))
            .ink()
            .ok_or("no icon left")?;
        if ink.w > 56 || ink.h > 56 {
            return Err(format!("{name}: more than its icon is drawn"));
        }
    }
    let text = p
        .crop(moved(button("text"), STEP))
        .ink()
        .ok_or("no text left")?;
    // The 560-wide outline is gone.
    eq(text.w < 400, true)
}

pub fn a_pending_button_looks_like_its_state() -> Result<(), String> {
    let (surface, _app) = show(View::Buttons);
    let p = page(&surface);
    for (_, r) in BUTTONS {
        eq(p.crop(moved(r, 2 * STEP)), p.crop(r))?;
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

/// Drawn through the app's cuts, as the desktop's PNGs and the panel draw it: a round button's
/// edge and bulb are black and white there, where `page` would show them antialiased.
pub fn buttons_golden() -> Result<(), String> {
    let (surface, app) = show(View::Buttons);
    let cut = ui::cuts(&app);
    let drawn = surface.render(&render::Zones {
        pictures: &[],
        cut: &cut,
    });
    golden!(Image::of(&drawn), "buttons")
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

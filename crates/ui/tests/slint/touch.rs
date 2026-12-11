use std::cell::RefCell;
use std::rc::Rc;

use render::{E1003, Rect, Surface};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use ui::gallery::{TARGETS_PER_COLUMN, TOUCH_SIZES};

use crate::{eq, ink_inside, page, taps_of, whole};

// View::TouchSizes, kept literal on purpose so it checks `ui::gallery::target_rect`: column c is at x = 32 + 468 c and 404 wide. Under its label (56 tall, then
// 16) the five rows are `size` tall, 16 apart; the three squares are 48 under the last row,
// 16 apart. The two buttons are 112 square at y 1260, x 32 and 208.
fn target(column: usize, k: usize) -> Rect {
    let (size, x) = (TOUCH_SIZES[column], 32 + 468 * column as u16);
    let gap = 16;
    if k < 5 {
        Rect::new(x, 32 + 56 + 16 + k as u16 * (size + gap), 404, size)
    } else {
        let y = 32 + 56 + 16 + 5 * size + 4 * gap + 48;
        Rect::new(x + (k as u16 - 5) * (size + gap), y, size, size)
    }
}

fn targets() -> impl Iterator<Item = (usize, Rect)> {
    (0..TOUCH_SIZES.len() * TARGETS_PER_COLUMN)
        .map(|i| (i, target(i / TARGETS_PER_COLUMN, i % TARGETS_PER_COLUMN)))
}

fn show() -> (Surface, ui::App) {
    let (surface, app) = Surface::new(E1003, ui::app);
    app.show_touch_sizes();
    app.show().unwrap();
    (surface, app)
}

fn tap(surface: &Surface, (x, y): (u16, u16)) {
    surface.press(x, y);
    surface.release(x, y);
}

/// The indices `target-tapped` is given, instead of the page flipping them.
fn indices(app: &ui::App) -> Rc<RefCell<Vec<i32>>> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    app.on_target_tapped(move |i| log.borrow_mut().push(i));
    seen
}

pub fn each_column_s_targets_are_exactly_its_size() -> Result<(), String> {
    for (i, r) in targets() {
        eq((i, ui::gallery::target_rect(i)), (i, (r.x, r.y, r.w, r.h)))?;
    }
    let (surface, app) = show();
    app.set_lit(ModelRc::new(VecModel::from(vec![true; 32])));
    let p = page(&surface);
    for (i, r) in targets() {
        // Ink to the edge of the box, and none within 9 px outside it.
        eq((i, ink_inside(&p, r)?), (i, whole(r)))?;
        eq((i, p.crop(r).is_black_and_white()), (i, true))?;
    }
    eq(
        (0..4).map(|c| target(c, 0).h).collect::<Vec<_>>(),
        TOUCH_SIZES.to_vec(),
    )
}

pub fn a_target_takes_its_last_pixel_and_nothing_outside() -> Result<(), String> {
    let (surface, app) = show();
    let seen = indices(&app);
    for (i, r) in targets() {
        let (x, y) = (r.x, r.y);
        let (right, bottom) = (r.right() - 1, r.bottom() - 1);
        for p in [(x, y), (right, bottom), (x, bottom), (right, y)] {
            seen.borrow_mut().clear();
            tap(&surface, p);
            eq((p, seen.borrow().clone()), (p, vec![i as i32]))?;
        }
        // One pixel outside on each side, whatever the size: no floor.
        for p in [(x - 1, y), (right + 1, y), (x, y - 1), (x, bottom + 1)] {
            seen.borrow_mut().clear();
            tap(&surface, p);
            eq((p, seen.borrow().clone()), (p, vec![]))?;
        }
    }
    Ok(())
}

pub fn a_tap_flips_one_target_in_black_and_white() -> Result<(), String> {
    let (surface, app) = show();
    // The 72 px column's second square.
    let r = target(1, 6);
    let at = (r.x + r.w / 2, r.y + r.h / 2);
    let before = page(&surface);
    tap(&surface, at);
    let after = page(&surface);
    let lit: Vec<bool> = app.get_lit().iter().collect();
    eq(lit.iter().enumerate().filter(|(_, on)| **on).count(), 1)?;
    eq(lit[TARGETS_PER_COLUMN + 6], true)?;
    let changed = after
        .changed_from(&before)
        .ok_or("the tap changed nothing")?;
    // The 4 px outline stays ink; the fill is what changes.
    let fill = Rect::new(r.x + 4, r.y + 4, r.w - 8, r.h - 8);
    eq((changed, after.crop(r).is_black_and_white()), (fill, true))?;
    eq(after.crop(r).grey.iter().all(|&g| g == 0 || g == 255), true)?;
    // For people to look at; no golden.
    let seen = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("touch-sizes.png");
    golden::write_png(&seen, &after).map_err(|e| e.to_string())?;
    // A second tap puts it back.
    tap(&surface, at);
    eq(page(&surface), before)
}

pub fn a_tap_in_the_gutter_lands_on_the_nearer_button() -> Result<(), String> {
    let (surface, app) = show();
    let taps = taps_of(&app);
    // The boxes end at 144 and start at 208; each reaches 32, so the areas meet at x = 176.
    for (x, who) in [
        (143, "reach-left"),
        (144, "reach-left"),
        (175, "reach-left"),
        (176, "reach-right"),
        (207, "reach-right"),
    ] {
        taps.borrow_mut().clear();
        tap(&surface, (x, 1316));
        eq((x, taps.borrow().clone()), (x, vec![who.to_string()]))?;
    }
    // Beyond the reach, either side of the pair: nothing.
    for x in [31, 321] {
        taps.borrow_mut().clear();
        tap(&surface, (x, 1316));
        eq((x, taps.borrow().clone()), (x, vec![]))?;
    }
    Ok(())
}

pub fn a_tap_redraws_only_around_its_target() -> Result<(), String> {
    let (surface, _app) = Surface::tracking(E1003, || {
        let app = ui::app();
        app.show_touch_sizes();
        app.show().unwrap();
        app
    });
    surface.settle();
    let r = target(1, 6);
    tap(&surface, (r.x + r.w / 2, r.y + r.h / 2));
    let areas = surface.changed_areas();
    // Slint marks the box; a style's ink reaches INK_BLEED outside it.
    let b = ui::INK_BLEED;
    let near = Rect::new(r.x - b, r.y - b, r.w + 2 * b, r.h + 2 * b).aligned(&E1003);
    eq(areas.is_empty(), false)?;
    for a in areas {
        eq((a, near.holds(a)), (a, true))?;
    }
    Ok(())
}

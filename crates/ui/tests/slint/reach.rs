use std::cell::RefCell;
use std::rc::Rc;

use render::Surface;
use ui::View;

use crate::{eq, page, show, taps_of};

// View::Reach: four controls on the edges of a widget at (270, 270), 540 square, reaching 27
// left, 18 top, 36 right and 45 bottom. Each box is 108 square.
const REACHING: [(&str, (u16, u16)); 4] = [
    // name, first and last pixel of its tap area on the axis it reaches along; the other axis
    // is the box's middle.
    ("left", (243, 377)),
    ("top", (252, 377)),
    ("right", (702, 845)),
    ("bottom", (702, 854)),
];

/// The press point at `along` for a control on `name`'s edge.
fn at(name: &str, along: u16) -> (u16, u16) {
    match name {
        "left" | "right" => (along, 540),
        _ => (540, along),
    }
}

pub type Taps = Rc<RefCell<Vec<String>>>;

/// Presses and releases `p`, and returns the names tapped.
pub fn tap(surface: &Surface, taps: &Taps, p: (u16, u16)) -> Vec<String> {
    taps.borrow_mut().clear();
    surface.press(p.0, p.1);
    surface.release(p.0, p.1);
    taps.borrow().clone()
}

fn names(n: &[&str]) -> Vec<String> {
    n.iter().map(|s| s.to_string()).collect()
}

pub fn a_press_in_the_reach_fires() -> Result<(), String> {
    let (surface, app) = show(View::Reach);
    let taps = taps_of(&app);
    for (name, (first, last)) in REACHING {
        for along in [first, last] {
            eq(tap(&surface, &taps, at(name, along)), names(&[name]))?;
        }
    }
    Ok(())
}

pub fn a_press_beyond_the_reach_does_not() -> Result<(), String> {
    let (surface, app) = show(View::Reach);
    let taps = taps_of(&app);
    for (name, (first, last)) in REACHING {
        // One pixel past the reach, at the far end the box's other side, and 1 px off the
        // side that reaches 0.
        let (outer, inner) = if name == "left" || name == "top" {
            (first - 1, last + 109)
        } else {
            (last + 1, first - 109)
        };
        for along in [outer, inner] {
            eq(tap(&surface, &taps, at(name, along)), names(&[]))?;
        }
    }
    // The left control's box spans y 486..594; its top and bottom do not reach.
    for y in [485, 594] {
        eq(tap(&surface, &taps, (324, y)), names(&[]))?;
    }
    Ok(())
}

pub fn a_small_control_outside_a_layout_keeps_the_touch_square() -> Result<(), String> {
    // A 36 px box at (1503, 297): its 72 px square is x 1485..1557, y 279..351.
    let (surface, app) = show(View::Reach);
    let taps = taps_of(&app);
    for p in [(1485, 279), (1556, 350), (1485, 350), (1556, 279)] {
        eq(tap(&surface, &taps, p), names(&["small"]))?;
    }
    for p in [(1484, 315), (1557, 315), (1521, 278), (1521, 351)] {
        eq(tap(&surface, &taps, p), names(&[]))?;
    }
    Ok(())
}

pub fn neighbours_split_their_gap() -> Result<(), String> {
    // Boxes end at 144 and start at 198; each reaches 27, so the areas meet at x = 171.
    let (surface, app) = show(View::Reach);
    let taps = taps_of(&app);
    for (x, who) in [(169, "a"), (170, "a"), (171, "b"), (172, "b")] {
        eq(tap(&surface, &taps, (x, 954)), names(&[who]))?;
    }
    Ok(())
}

pub fn a_press_in_the_reach_looks_pressed_only_in_the_box() -> Result<(), String> {
    // The left control's box is (270, 486) 108 square; press in its reach, 20 px left of it.
    let (surface, _app) = show(View::Reach);
    let before = page(&surface);
    surface.press(250, 540);
    let down = page(&surface);
    // Inside the box a corner turns to ink; outside it, paper stays.
    eq((before.at(274, 490), down.at(274, 490)), (255, 0))?;
    for (x, y) in [(269, 540), (260, 540), (250, 540), (324, 485), (324, 594)] {
        eq(down.at(x, y), 255)?;
    }
    surface.release(250, 540);
    Ok(())
}

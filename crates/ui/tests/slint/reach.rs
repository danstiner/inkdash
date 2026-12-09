use std::cell::RefCell;
use std::rc::Rc;

use render::Surface;
use ui::View;

use crate::{eq, page, show, taps_of};

// View::Reach: four controls on the edges of a widget at (240, 240), 480 square, reaching 24
// left, 16 top, 32 right and 40 bottom. Each box is 112 square.
const REACHING: [(&str, (u16, u16)); 4] = [
    // name, first and last pixel of its tap area on the axis it reaches along; the other axis
    // is the box's middle.
    ("left", (216, 351)),
    ("top", (224, 351)),
    ("right", (608, 751)),
    ("bottom", (608, 759)),
];

/// The press point at `along` for a control on `name`'s edge.
fn at(name: &str, along: u16) -> (u16, u16) {
    match name {
        "left" | "right" => (along, 480),
        _ => (480, along),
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
            (first - 1, last + 113)
        } else {
            (last + 1, first - 113)
        };
        for along in [outer, inner] {
            eq(tap(&surface, &taps, at(name, along)), names(&[]))?;
        }
    }
    // The left control's box spans y 424..536; its top and bottom do not reach.
    for y in [423, 536] {
        eq(tap(&surface, &taps, (294, y)), names(&[]))?;
    }
    Ok(())
}

pub fn a_small_control_outside_a_layout_keeps_the_touch_square() -> Result<(), String> {
    // A 36 px box at (1504, 264): its 72 px square is x 1486..1558, y 246..318.
    let (surface, app) = show(View::Reach);
    let taps = taps_of(&app);
    for p in [(1486, 246), (1557, 317), (1486, 317), (1557, 246)] {
        eq(tap(&surface, &taps, p), names(&["small"]))?;
    }
    for p in [(1485, 282), (1558, 282), (1522, 245), (1522, 318)] {
        eq(tap(&surface, &taps, p), names(&[]))?;
    }
    Ok(())
}

pub fn neighbours_split_their_gap() -> Result<(), String> {
    // Boxes end at 144 and start at 192; each reaches 24, so the areas meet at x = 168.
    let (surface, app) = show(View::Reach);
    let taps = taps_of(&app);
    for (x, who) in [(166, "a"), (167, "a"), (168, "b"), (169, "b")] {
        eq(tap(&surface, &taps, (x, 856)), names(&[who]))?;
    }
    Ok(())
}

pub fn a_press_in_the_reach_looks_pressed_only_in_the_box() -> Result<(), String> {
    // The left control's box is (240, 424) 112 square; press in its reach, 20 px left of it.
    let (surface, _app) = show(View::Reach);
    let before = page(&surface);
    surface.press(220, 480);
    let down = page(&surface);
    // Inside the box a corner turns to ink; outside it, paper stays.
    eq((before.at(244, 428), down.at(244, 428)), (255, 0))?;
    for (x, y) in [(239, 480), (230, 480), (220, 480), (294, 423), (294, 536)] {
        eq(down.at(x, y), 255)?;
    }
    surface.release(220, 480);
    Ok(())
}

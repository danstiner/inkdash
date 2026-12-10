use golden::{Image, eq};
use render::{ControlBox, E1003, LookStore, Pipeline, Rect, Zones};
use slint::ComponentHandle;
use ui::View;

use crate::{centre, show, taps_of};

const VIEWS: [View; 3] = [View::Buttons, View::Checkbox, View::Navigation];

pub fn pipeline(view: View) -> Pipeline<ui::App> {
    Pipeline::new(E1003, ui::INK_BLEED, move || {
        let app = ui::app();
        app.set_view(view);
        app.show().unwrap();
        app
    })
}

/// A look, with the levels the frame shown had where it covers.
#[derive(Debug, PartialEq)]
pub struct Made {
    area: Rect,
    pressed: Vec<u16>,
    normal: Vec<u16>,
}

/// The looks of `boxes`, one a control.
fn made(p: &mut Pipeline<ui::App>, boxes: &[ControlBox]) -> Vec<Option<Made>> {
    let mut store = LookStore::plain();
    let looks = p.looks(boxes, &mut store);
    let own = |l: render::Look| Made {
        area: l.area,
        pressed: l.pressed.to_vec(),
        normal: p.shown().area(l.area),
    };
    looks.into_iter().map(|l| l.map(own)).collect()
}

/// Each control of `view`, with its look.
fn looks(view: View) -> Vec<(ControlBox, Option<Made>)> {
    let mut p = pipeline(view);
    let boxes = ui::controls(p.next());
    let looks = made(&mut p, &boxes);
    boxes.into_iter().zip(looks).collect()
}

/// The pixels of `look` inside `r`, as `(x, y, pressed, normal)`.
fn inside(look: &Made, r: Rect) -> Vec<(u16, u16, u8, u8)> {
    let pressed = E1003.unpack(look.area.w, &look.pressed);
    let normal = E1003.unpack(look.area.w, &look.normal);
    let mut found = Vec::new();
    for (i, (&p, &n)) in pressed.iter().zip(&normal).enumerate() {
        let x = look.area.x + (i % usize::from(look.area.w)) as u16;
        let y = look.area.y + (i / usize::from(look.area.w)) as u16;
        if r.contains(x, y) {
            found.push((x, y, p, n));
        }
    }
    found
}

pub fn each_pressed_look_is_the_one_m1_drew() -> Result<(), String> {
    let mut seen = 0;
    for view in VIEWS {
        for (c, look) in looks(view) {
            let look = look.ok_or("a control has no look")?;
            // M1's way: press the centre of the tap box and draw with the drawn box as a cut zone.
            let (surface, _app) = show(view);
            let (x, y) = centre(c.tap);
            surface.press(x, y);
            let cut = [c.drawn];
            let down = surface.render(&Zones {
                pictures: &[],
                cut: &cut,
            });
            eq(down.area(look.area), look.pressed)?;
            // The rect M1 saw change is inside the area.
            let (calm, _app) = show(view);
            let before = Image::of(&calm.render(&Zones {
                pictures: &[],
                cut: &cut,
            }));
            let changed = Image::of(&down)
                .changed_from(&before)
                .ok_or("the press changed nothing")?;
            eq(look.area.holds(changed), true)?;
            seen += 1;
        }
    }
    // Icon, circle, circle on, text, checkbox, checkbox checked, close, back, previous, next.
    eq(seen, 14)
}

pub fn a_look_stays_in_its_drawn_box_on_the_grid() -> Result<(), String> {
    for view in VIEWS {
        for (c, look) in looks(view) {
            let look = look.ok_or("a control has no look")?;
            let wide = c.drawn.aligned(&E1003);
            eq(
                look.area == look.area.aligned(&E1003) && wide.holds(look.area),
                true,
            )?;
            let n = look.area.words() * usize::from(look.area.h);
            eq((look.normal.len(), look.pressed.len()), (n, n))?;
            let all = inside(&look, look.area);
            let drawn = inside(&look, c.drawn);
            eq(drawn.iter().all(|&(_, _, p, _)| p == 0 || p == 15), true)?;
            eq(drawn.iter().any(|&(_, _, p, n)| p != n), true)?;
            let outside = all.len() - drawn.len();
            let same = all.iter().filter(|(_, _, p, n)| p == n).count();
            eq(same >= outside, true)?;
            let stays = |&(x, y, p, n): &(u16, u16, u8, u8)| c.drawn.contains(x, y) || p == n;
            eq(all.iter().all(stays), true)?;
        }
    }
    Ok(())
}

pub fn a_checkbox_row_s_look_is_its_box() -> Result<(), String> {
    let all = looks(View::Checkbox);
    let (row, look) = all.first().ok_or("no rows")?;
    let look = look.as_ref().ok_or("no look")?;
    let b = Rect::new(row.drawn.x, row.drawn.y + 18, 36, 36);
    eq(
        (look.area, row.drawn.aligned(&E1003).holds(look.area)),
        (b.aligned(&E1003), true),
    )?;
    eq(look.area.w < row.drawn.w, true)
}

pub fn taking_looks_fires_nothing_and_leaves_the_frame() -> Result<(), String> {
    let mut p = pipeline(View::Buttons);
    p.first(&Zones::default());
    let first = p.shown().levels.clone();
    let taps = taps_of(p.next());
    let boxes = ui::controls(p.next());
    eq(made(&mut p, &boxes).iter().all(Option::is_some), true)?;
    eq(taps.borrow().len(), 0)?;
    // Nothing is left to redraw, and the whole screen is still the first frame.
    eq(p.advance(|_| {}, &Zones::default()).len(), 0)?;
    p.first(&Zones::default());
    eq(p.shown().levels == first, true)
}

pub fn a_look_follows_an_update() -> Result<(), String> {
    let mut p = pipeline(View::Buttons);
    p.first(&Zones::default());
    let old = ui::controls(p.next());
    made(&mut p, &old);
    p.advance(|app| app.set_view(View::Checkbox), &Zones::default());
    let boxes = ui::controls(p.next());
    let fresh = looks(View::Checkbox);
    eq(boxes.len(), fresh.len())?;
    let now = made(&mut p, &boxes);
    eq(now.iter().all(Option::is_some), true)?;
    eq(now, fresh.into_iter().map(|(_, l)| l).collect::<Vec<_>>())
}

/// A handler on press, or a focus a press leaves behind, would show here on any page.
pub fn on_every_view_looks_repeat_and_leave_nothing_to_draw() -> Result<(), String> {
    use View::*;
    for view in [
        Glyphs,
        Tokens,
        Fit,
        Text,
        Icons,
        Buttons,
        SizedButtons,
        Checkbox,
        SizedCheckbox,
        SizedIcon,
        Navigation,
        SizedNavigation,
        SizedPage,
        Reach,
        Dashboard,
        SizedWidgets,
        ReachWidget,
        TouchSizes,
    ] {
        let mut p = pipeline(view);
        p.first(&Zones::default());
        let first = p.shown().levels.clone();
        let taps = taps_of(p.next());
        let boxes = ui::controls(p.next());
        let looks = made(&mut p, &boxes);
        let again = made(&mut p, &boxes);
        let sent = p.advance(|_| {}, &Zones::default());
        let problem = if again != looks {
            "the looks differ on the second ask"
        } else if !sent.is_empty() {
            "the next advance sent an update"
        } else if p.draws() != 1 {
            "the next advance had something to draw"
        } else if p.shown().levels != first {
            "the frame shown changed"
        } else if !taps.borrow().is_empty() {
            "a tap fired"
        } else if redrawn(&mut p) != first {
            "the component no longer draws the first frame"
        } else {
            continue;
        };
        return Err(format!("{view:?}: {problem}"));
    }
    Ok(())
}

/// The frame shown after the whole screen is drawn again.
fn redrawn<T>(p: &mut Pipeline<T>) -> Vec<u16> {
    p.first(&Zones::default());
    p.shown().levels.clone()
}

use golden::{Image, eq};
use render::{ControlBox, E1003, Frame, Look, Pipeline, Rect, Zones};
use slint::ComponentHandle;
use ui::View;

use crate::{centre, show, taps_of};

const VIEWS: [View; 3] = [View::Buttons, View::Checkbox, View::Navigation];

/// Every page.
const ALL: [View; 18] = {
    use View::*;
    [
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
    ]
};

fn touch_sizes() -> Pipeline<ui::App> {
    Pipeline::new(E1003, ui::INK_BLEED, || {
        let app = ui::app();
        app.show_touch_sizes();
        app.show().unwrap();
        app
    })
}

pub fn pipeline(view: View) -> Pipeline<ui::App> {
    Pipeline::new(E1003, ui::INK_BLEED, move || {
        let app = ui::app();
        app.set_view(view);
        app.show().unwrap();
        app
    })
}

/// Each control of `view`, with its look, and the pipeline whose frames hold the looks.
fn looks(view: View) -> (Pipeline<ui::App>, Vec<(ControlBox, Option<Look>)>) {
    let mut p = pipeline(view);
    let boxes = ui::controls(p.next());
    let looks = p.looks(&boxes);
    let all = boxes.into_iter().zip(looks).collect();
    (p, all)
}

/// The pixels of `look` inside `r`, as `(x, y, pressed, normal)`.
fn inside(p: &Pipeline<ui::App>, look: &Look, r: Rect) -> Vec<(u16, u16, u8, u8)> {
    let pressed = E1003.unpack(look.area.w, &p.pressed().area(look.area));
    let normal = E1003.unpack(look.area.w, &p.shown().area(look.area));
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
        let (p, all) = looks(view);
        for (c, look) in all {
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
            eq(down.area(look.area), p.pressed().area(look.area))?;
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
        let (p, all) = looks(view);
        for (c, look) in all {
            let look = look.ok_or("a control has no look")?;
            let wide = c.drawn.aligned(&E1003);
            eq(
                look.area == look.area.aligned(&E1003) && wide.holds(look.area),
                true,
            )?;
            let all = inside(&p, &look, look.area);
            let drawn = inside(&p, &look, c.drawn);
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
    let (_, all) = looks(View::Checkbox);
    let (row, look) = all.first().ok_or("no rows")?;
    let look = look.as_ref().ok_or("no look")?;
    let b = Rect::new(row.drawn.x, row.drawn.y + 18, 36, 36);
    eq(
        (look.area, row.drawn.aligned(&E1003).holds(look.area)),
        (b.aligned(&E1003), true),
    )?;
    eq(look.area.w < row.drawn.w, true)
}

pub fn normal_is_the_frame_before_the_press() -> Result<(), String> {
    for view in VIEWS {
        let mut p = pipeline(view);
        p.first(&Zones::default());
        let before = Frame {
            panel: E1003,
            levels: p.shown().levels.clone(),
        };
        let boxes = ui::controls(p.next());
        // The release loads this frame, so the looks must leave it as it was.
        p.looks(&boxes);
        eq(p.shown().levels == before.levels, true)?;
    }
    Ok(())
}

pub fn taking_looks_fires_nothing_and_leaves_the_frame() -> Result<(), String> {
    let mut p = pipeline(View::Buttons);
    p.first(&Zones::default());
    let first = p.shown().levels.clone();
    let taps = taps_of(p.next());
    let boxes = ui::controls(p.next());
    eq(p.looks(&boxes).iter().all(Option::is_some), true)?;
    eq(taps.borrow().len(), 0)?;
    // Nothing is left to redraw, and the whole screen is still the first frame.
    eq(p.advance(|_| {}, &Zones::default()), vec![])?;
    p.first(&Zones::default());
    eq(p.shown().levels == first, true)
}

pub fn a_look_follows_an_update() -> Result<(), String> {
    let mut p = pipeline(View::Buttons);
    p.first(&Zones::default());
    let old = ui::controls(p.next());
    p.looks(&old);
    p.advance(|app| app.set_view(View::Checkbox), &Zones::default());
    let boxes = ui::controls(p.next());
    let (fresh, wanted) = looks(View::Checkbox);
    eq(boxes.len(), wanted.len())?;
    let now = p.looks(&boxes);
    eq(now.iter().all(Option::is_some), true)?;
    eq(
        now.clone(),
        wanted.iter().map(|(_, l)| *l).collect::<Vec<_>>(),
    )?;
    // And in the pressed frame, the same pixels as a pipeline that drew the page itself.
    for look in now.into_iter().flatten() {
        eq(
            p.pressed().area(look.area) == fresh.pressed().area(look.area),
            true,
        )?;
    }
    Ok(())
}

/// The controls of every page the device shows never overlap on the grid: each look is laid
/// into its own place in the pressed frame, and a control that overlaps one placed before it
/// has none. The `sized-*` fixtures are left out: their default sizes are made to overlap.
pub fn no_page_has_overlapping_controls() -> Result<(), String> {
    let pages = ui::views().iter().map(|&(name, view)| (name, view));
    for (view, p) in pages
        .map(|(n, v)| (n, pipeline(v)))
        .chain([("touch-sizes", touch_sizes())])
    {
        let boxes = ui::controls(p.next());
        for (i, a) in boxes.iter().enumerate() {
            let a = a.drawn.aligned(&E1003);
            for b in &boxes[i + 1..] {
                let overlap = a.intersects(&b.drawn.aligned(&E1003));
                eq((view, overlap, a, b.drawn), (view, false, a, b.drawn))?;
            }
        }
    }
    Ok(())
}

/// A handler on press, or a focus a press leaves behind, would show here on any page.
pub fn on_every_view_looks_repeat_and_leave_nothing_to_draw() -> Result<(), String> {
    for view in ALL {
        let mut p = pipeline(view);
        p.first(&Zones::default());
        let first = p.shown().levels.clone();
        let taps = taps_of(p.next());
        let boxes = ui::controls(p.next());
        let looks = p.looks(&boxes);
        let again = p.looks(&boxes);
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

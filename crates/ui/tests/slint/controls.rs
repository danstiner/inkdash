use golden::golden;
use render::{ControlBox, E1003, Rect, Surface, Zones};
use slint::ComponentHandle;
use ui::View;

use crate::buttons::BUTTONS;
use crate::checkbox::row;
use crate::navigation::{CLOSE, DOWN, UP};
use crate::reach::tap;
use crate::{MARGIN, SPAN, centre, eq, page, show, sized, taps_of};

/// The `sized-*` fixtures, each at the sizes its own tests use.
const SIZED: [(View, [(u16, u16); 3]); 6] = [
    (View::SizedButtons, [(112, 112), (224, 112), (404, 224)]),
    (View::SizedCheckbox, [(272, 72), (SPAN, 72), (952, 216)]),
    (View::SizedIcon, [(36, 0), (54, 0), (108, 0)]),
    (View::SizedNavigation, [(368, 112), (560, 112), (952, 224)]),
    (View::SizedPage, [(936, 702), (1404, 1053), (1872, 1404)]),
    (View::SizedWidgets, [(272, 168), (404, 224), (SPAN, 1052)]),
];

/// Every page: the gallery's views, the reach fixtures and the sized ones.
fn every_page() -> Vec<(Surface, ui::App)> {
    let mut pages: Vec<_> = ui::gallery::views().iter().map(|(_, v)| show(*v)).collect();
    pages.extend([View::Reach, View::ReachWidget].map(show));
    for (view, sizes) in SIZED {
        pages.extend(sizes.map(|size| sized(view, size)));
    }
    pages
}

/// A control whose tap box is its drawn box: at least 72 px each way, reaching nowhere.
fn plain(r: Rect) -> ControlBox {
    ControlBox { drawn: r, tap: r }
}

/// The controls page lists, in the page's order, Back and Close, then the To do rows and the
/// lights' circles, the text button, the pager's down, and the two icon buttons: 11. The disabled
/// and pending circles, and the pager's up on 1 / 3, are not listed.
pub fn the_controls_page_lists_its_live_controls() -> Result<(), String> {
    let (_surface, app) = show(View::Controls);
    let list = ui::controls(&app);
    let [_back, _close, rest @ ..] = &list[..] else {
        return Err("no controls".into());
    };
    let [minus, circle, circle_on, text] = BUTTONS.map(|(_, r)| plain(r));
    eq(
        rest.to_vec(),
        vec![
            plain(row(0)),
            circle_on,
            plain(row(1)),
            circle,
            plain(row(2)),
            text,
            plain(DOWN),
            minus,
            plain(Rect::new(116, 1204, 112, 112)),
        ],
    )
}

pub fn a_tap_box_is_the_drawn_box_and_its_reach_and_never_under_72() -> Result<(), String> {
    // View::Reach, as reach.rs has it: 112 px boxes that reach (left, top, right, bottom), and
    // a 36 px box that reaches nowhere.
    let (_surface, app) = show(View::Reach);
    let reaching = |x: u16, y: u16, (left, top, right, bottom): (u16, u16, u16, u16)| ControlBox {
        drawn: Rect::new(x, y, 112, 112),
        tap: Rect::new(x - left, y - top, 112 + left + right, 112 + top + bottom),
    };
    let small = ControlBox {
        drawn: Rect::new(1504, 264, 36, 36),
        tap: Rect::new(1486, 246, 72, 72),
    };
    eq(
        ui::controls(&app),
        vec![
            reaching(424, 240, (0, 16, 0, 0)),
            small,
            reaching(240, 424, (24, 0, 0, 0)),
            reaching(608, 424, (0, 0, 32, 0)),
            reaching(424, 608, (0, 0, 0, 40)),
            reaching(32, 800, (0, 0, 24, 0)),
            reaching(192, 800, (24, 0, 0, 0)),
        ],
    )?;
    for (_surface, app) in every_page() {
        for c in ui::controls(&app) {
            // A box that starts on a half pixel (the reach widget's, at y = 499.5) draws into
            // one pixel no press lands on: `drawn` has it, `tap` does not.
            let d = c.drawn;
            let pressable = Rect::new(d.x + 1, d.y + 1, d.w - 1, d.h - 1);
            eq(
                (c.tap.holds(pressable), c.tap.w >= 72, c.tap.h >= 72),
                (true, true, true),
            )
            .map_err(|e| format!("{:?} {c:?}: {e}", app.get_view()))?;
        }
    }
    Ok(())
}

/// The panel updates areas on its 4-px columns, and a press draws in the control's box widened
/// to them, so a box off them flashes paper beside it on release: every drawn box is its own
/// aligned box (x and width multiples of `E1003.align_x`).
pub fn every_control_is_drawn_on_the_panels_columns() -> Result<(), String> {
    let (surface, touch) = Surface::new(E1003, ui::app);
    touch.show_touch_sizes();
    touch.show().unwrap();
    let mut pages = every_page();
    pages.push((surface, touch));
    let mut seen = 0;
    for (_surface, app) in pages {
        for c in ui::controls(&app) {
            seen += 1;
            eq(c.drawn.aligned(&E1003), c.drawn)
                .map_err(|e| format!("{:?} {c:?}: {e}", app.get_view()))?;
        }
    }
    eq(seen > 0, true)
}

pub fn tap_boxes_never_overlap() -> Result<(), String> {
    let mut seen = 0;
    for (_surface, app) in every_page() {
        let list = ui::controls(&app);
        seen += list.len();
        for (i, a) in list.iter().enumerate() {
            if let Some(b) = list[i + 1..].iter().find(|b| a.tap.intersects(&b.tap)) {
                return Err(format!("{:?}: {a:?} and {b:?}", app.get_view()));
            }
        }
    }
    eq(seen > 0, true)
}

pub fn a_tap_anywhere_in_a_tap_box_fires_that_control() -> Result<(), String> {
    let mut seen = 0;
    for (surface, app) in every_page() {
        // This page's Back and Close call nothing; the navigation page has them too.
        if app.get_view() == View::SizedPage {
            continue;
        }
        let (taps, list) = (taps_of(&app), ui::controls(&app));
        // What each control fires, from the middle of its drawn box.
        let fires: Vec<_> = list
            .iter()
            .map(|c| {
                let fired = tap(&surface, &taps, centre(c.drawn));
                app.set_today_page(1);
                fired
            })
            .collect();
        app.set_today_page(1);
        for (c, own) in list.iter().zip(&fires) {
            eq(own.len(), 1)?;
            seen += 1;
            let (x, y) = (i32::from(c.tap.x), i32::from(c.tap.y));
            let (r, b) = (i32::from(c.tap.right()) - 1, i32::from(c.tap.bottom()) - 1);
            let corners = [(x, y), (r, y), (x, b), (r, b)];
            // One pixel out from each corner, both ways.
            let outside = [
                (x - 1, y),
                (x, y - 1),
                (r + 1, y),
                (r, y - 1),
                (x - 1, b),
                (x, b + 1),
                (r + 1, b),
                (r, b + 1),
            ];
            for (px, py) in corners.into_iter().chain(outside) {
                let (Ok(px), Ok(py)) = (u16::try_from(px), u16::try_from(py)) else {
                    continue;
                };
                if !E1003.screen().contains(px, py) {
                    continue;
                }
                // The list says whose pixel this is: a neighbour's, when two tap boxes meet.
                let owner = list.iter().position(|o| o.tap.contains(px, py));
                let expected = owner.map(|i| fires[i].clone()).unwrap_or_default();
                let fired = tap(&surface, &taps, (px, py));
                // The pager turns the list: back to its first page for the next tap.
                app.set_today_page(1);
                eq(fired, expected)
                    .map_err(|e| format!("{:?} {c:?} at ({px}, {py}): {e}", app.get_view()))?;
            }
        }
    }
    eq(seen > 0, true)
}

pub fn the_list_follows_the_view() -> Result<(), String> {
    let (_surface, controls) = show(View::Controls);
    let list = ui::controls(&controls);
    let (_surface, app) = show(View::Reach);
    let reach = ui::controls(&app);
    eq((list.len(), reach.len(), reach == list), (11, 7, false))?;
    // With no draw between: listing makes Slint swap what is under an `if`.
    app.set_view(View::Controls);
    eq(ui::controls(&app), list)?;
    app.set_view(View::Type);
    eq(ui::controls(&app), Vec::new())
}

pub fn listing_disturbs_no_press_and_draws_nothing() -> Result<(), String> {
    let (surface, app) = show(View::Controls);
    let (taps, idle) = (taps_of(&app), page(&surface));
    let list = ui::controls(&app);
    eq(&page(&surface), &idle)?;
    // A press held while the list is made keeps its look and fires on the lift.
    let at = centre(BUTTONS[0].1);
    surface.press(at.0, at.1);
    let held = page(&surface);
    eq((ui::controls(&app), held != idle), (list, true))?;
    eq(&page(&surface), &held)?;
    surface.release(at.0, at.1);
    eq(taps.borrow().clone(), vec!["minus".to_string()])?;
    // Slint is left with nothing to redraw.
    let (tracking, app) = Surface::tracking(E1003, ui::app);
    app.set_view(View::Controls);
    app.show().unwrap();
    tracking.settle();
    eq(ui::controls(&app).len(), 11)?;
    eq(tracking.render_changed(&Zones::default()).len(), 0)
}

pub fn a_hidden_or_absent_control_is_not_listed() -> Result<(), String> {
    // Back and Close, and the live controls: a chevron with nowhere to go, and the circles that
    // are disabled or pending, are hidden.
    let (_surface, app) = show(View::Controls);
    let list = ui::controls(&app);
    let back = list.first().ok_or("no controls")?;
    eq(
        (back.drawn.x, back.drawn.y, back.drawn.h),
        (MARGIN, 40, 112),
    )?;
    // Back reaches the screen's corner, half way to the title at x = 656, and 16 px down.
    eq(
        back.tap,
        Rect::new(0, 0, (back.drawn.right() + 656) / 2, 168),
    )?;
    let close = ControlBox {
        drawn: CLOSE,
        tap: Rect::new(1748, 0, 124, 168),
    };
    eq(list[1], close)?;
    let hidden = [
        UP,
        Rect::new(488, 1204, 112, 112),
        Rect::new(956, 1204, 112, 112),
    ];
    eq(list.iter().any(|c| hidden.contains(&c.drawn)), false)?;
    // A page with no Back hides it and keeps Close.
    let (_surface, app) = sized(View::SizedPage, (1872, 1404));
    eq(ui::controls(&app), vec![*back, close])?;
    app.set_probe_back("".into());
    eq(ui::controls(&app), vec![close])?;
    app.set_probe_back("Gallery".into());
    eq(ui::controls(&app), vec![*back, close])
}

pub fn controls_golden() -> Result<(), String> {
    let (surface, _app) = show(View::Controls);
    golden!(page(&surface), "controls")
}

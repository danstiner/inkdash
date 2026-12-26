//! The cooking pages' frame and the actions widget, drawn: each part stays in its column, and a
//! minute is DU inside the time's cut.

use golden::eq;
use render::{Rect, Surface, Update, Waveform, Zones};
use slint::{ComponentHandle, Model, ModelRc};
use ui::{ActionButtons, ActionKind, ClockText, Cooking, View, WidgetKind};

use crate::looks::pipeline;
use crate::{ink_in, ink_inside, page, show, sized};

/// The frame's areas, in px: the main area, and in the side column the time and the failure row.
const MAIN: Rect = Rect::new(32, 184, 1340, 1188);
const TIME: Rect = Rect::new(1436, 32, 312, 128);
const FAILURE: Rect = Rect::new(1436, 1316, 404, 56);
/// The actions widget's slot in `sized`, at the margins, and Bottom 4 of the dashboard.
const SLOT: Rect = Rect::new(32, 32, 404, 224);
const BOTTOM_4: Rect = Rect::new(1436, 1148, 404, 224);

fn clock(app: &ui::App, hours: &str, rest: &str) {
    let text = app.global::<ClockText>();
    text.set_hours(hours.into());
    text.set_rest(rest.into());
}

pub fn long_texts_stay_in_their_areas_and_the_main_area_is_clear() -> Result<(), String> {
    let (surface, app) = show(View::Cooking);
    let long = "W".repeat(80);
    app.set_probe_title(long.as_str().into());
    // The widest time a locale has: fr-CA's.
    clock(&app, "08", " h 08");
    app.global::<Cooking>().set_failure(long.as_str().into());
    let p = page(&surface);
    // The title ends in the main area, cut within a letter of its end; the gallery's ruled box
    // is the main area, whole.
    let title = ink_in(&p, Rect::new(116, 32, 1320, 128)).ok_or("no title")?;
    eq(
        (title.x >= 132, (1272..=1372).contains(&title.right())),
        (true, true),
    )?;
    eq(ink_in(&p, Rect::new(0, 176, 1436, 1228)), Some(MAIN))?;
    // The title is capitals alone: Close's middle is on theirs, within half a pixel.
    let close = ui::controls(&app)[1].drawn;
    eq(
        (2 * title.y + title.h).abs_diff(2 * close.y + close.h) <= 1,
        true,
    )?;
    // The side column's texts keep to it, and the time to its box, clear of Close.
    for area in [TIME, FAILURE] {
        ink_inside(&p, area).map_err(|e| format!("{area:?}: {e}"))?;
    }
    eq(ui::controls(&app)[1].tap.x >= TIME.right(), true)
}

/// What the panel is sent when the time goes from `from` to `to`, and the time's cut.
fn minute(from: (&str, &str), to: (&str, &str)) -> (Vec<Update>, Rect) {
    let mut p = pipeline(View::Cooking);
    clock(p.next(), from.0, from.1);
    let cut = ui::cuts(p.next());
    let zones = Zones {
        pictures: &[],
        cut: &cut,
    };
    p.first(&zones);
    (p.advance(|app| clock(app, to.0, to.1), &zones), cut[0])
}

pub fn a_minute_is_du_inside_the_time_s_cut() -> Result<(), String> {
    // A minute, an hour that gains a digit and moves the minutes, and the widest time.
    for (from, to) in [
        (("9", ":41"), ("9", ":42")),
        (("9", ":59"), ("10", ":00")),
        (("08", " h 07"), ("08", " h 08")),
    ] {
        let (sent, cut) = minute(from, to);
        eq(cut, TIME)?;
        let du = sent
            .iter()
            .all(|u| u.waveform == Waveform::Du && cut.holds(u.area));
        eq((to, !sent.is_empty() && du), (to, true)).map_err(|e| format!("{sent:?}: {e}"))?;
    }
    Ok(())
}

/// The actions widget alone at the margins, 404 x 224, with `buttons` Cook buttons.
fn actions(buttons: usize) -> (Surface, ui::App) {
    let (surface, app) = sized(View::SizedWidgets, (404, 224));
    app.set_probe_widget(WidgetKind::Actions);
    set_buttons(&app, 0, buttons);
    (surface, app)
}

/// Gives slot `slot` its buttons, and the slots before it none.
fn set_buttons(app: &ui::App, slot: usize, buttons: usize) {
    let mut slots = vec![ModelRc::default(); slot];
    slots.push(ModelRc::from(vec![ActionKind::Cook; buttons].as_slice()));
    app.global::<ActionButtons>()
        .set_by_slot(ModelRc::from(slots.as_slice()));
}

pub fn the_action_buttons_tap_boxes_fill_the_slot_and_go_on_by_its_reach() -> Result<(), String> {
    let (surface, app) = actions(1);
    let button = ui::controls(&app)[0];
    // Its circle, 12 px inside the control, starts with the label 8 px into the slot.
    eq(button.drawn, Rect::new(32 - 4, 32 + 56, 112, 112))?;
    eq(button.tap, SLOT)?;
    // The longest failure stays in the slot, in the label's place.
    app.global::<Cooking>()
        .set_failure("W".repeat(80).as_str().into());
    ink_inside(&page(&surface), SLOT).map(|_| ())?;

    // Three fill the slot: each tap box goes halfway to the next circle, edge to edge.
    let (_surface, app) = actions(3);
    let taps: Vec<_> = ui::controls(&app).iter().map(|c| c.tap).collect();
    eq(
        taps,
        vec![
            Rect::new(32, 32, 127, 224),
            Rect::new(32 + 127, 32, 150, 224),
            Rect::new(32 + 277, 32, 127, 224),
        ],
    )?;

    let (_surface, app) = show(View::Dashboard);
    app.get_widgets().set_row_data(8, WidgetKind::Actions);
    set_buttons(&app, 8, 1);
    let tap = ui::controls(&app)[0].tap;
    eq(
        (
            tap.x < BOTTOM_4.x,
            tap.right() > BOTTOM_4.right(),
            tap.bottom() > BOTTOM_4.bottom(),
        ),
        (true, true, true),
    )
}

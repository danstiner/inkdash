//! The cooking pages' frame and the Cook button, drawn: each part stays in its column, a minute
//! is DU inside the time's cut, and a failure is a GC16 of its row alone.

use std::time::{Duration, Instant};

use golden::eq;
use render::{Rect, Surface, Update, Waveform, Zones};
use slint::ComponentHandle;
use ui::actions::Actions;
use ui::cooking::{Page, View as Rules};
use ui::{ClockText, Cooking, PageEvents, View, WidgetKind};

use crate::looks::pipeline;
use crate::{centre, ink_in, ink_inside, page, pressed_in, show, sized};

/// The frame's areas, in px: the main area, and in the side column the time, the weekday and
/// date, and the failure row.
const MAIN: Rect = Rect::new(32, 184, 1340, 1188);
const TIME: Rect = Rect::new(1436, 32, 312, 128);
const DAYS: Rect = Rect::new(1436, 184, 404, 104);
const FAILURE: Rect = Rect::new(1436, 1316, 404, 56);
/// The Cook widget's slot in `sized`, at the margins, and Bottom 4 of the dashboard.
const SLOT: Rect = Rect::new(32, 32, 404, 224);
const BOTTOM_4: Rect = Rect::new(1436, 1148, 404, 224);

fn clock(app: &ui::App, hours: &str, rest: &str, days: &str) {
    let text = app.global::<ClockText>();
    text.set_hours(hours.into());
    text.set_rest(rest.into());
    text.set_weekday(days.into());
    text.set_date(days.into());
}

/// The rules after the cookbook did not come.
fn failed() -> Rules {
    let (mut rules, mut actions, at) = (Rules::default(), Actions::default(), Instant::now());
    rules.tap(Page::Picker, None, &mut actions, at);
    let ended = actions.tick(at + Duration::from_secs(3600)).unwrap();
    assert!(rules.ended(ended));
    rules
}

pub fn long_texts_stay_in_their_areas_and_the_main_area_is_clear() -> Result<(), String> {
    let (surface, app) = show(View::Cooking);
    let long = "W".repeat(80);
    app.set_probe_title(long.as_str().into());
    // The widest time a locale has: fr-CA's.
    clock(&app, "08", " h 08", &long);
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
    // The side column's texts keep to it, and the time to its box, clear of Close.
    for area in [TIME, DAYS, FAILURE] {
        ink_inside(&p, area).map_err(|e| format!("{area:?}: {e}"))?;
    }
    eq(ui::controls(&app)[1].tap.x >= TIME.right(), true)
}

pub fn without_back_or_a_time_the_title_starts_at_the_margin_and_nothing_is_cut()
-> Result<(), String> {
    let (surface, app) = show(View::Cooking);
    app.set_probe_back("".into());
    let title = ink_in(&page(&surface), Rect::new(0, 32, 1372, 128)).ok_or("no title")?;
    eq(
        ((32..=44).contains(&title.x), ui::controls(&app).len()),
        (true, 1),
    )?;
    eq(ui::cuts(&app), Vec::new())
}

/// What the panel is sent when the time goes from `from` to `to`, and the time's cut.
fn minute(from: (&str, &str), to: (&str, &str)) -> (Vec<Update>, Rect) {
    let mut p = pipeline(View::Cooking);
    clock(p.next(), from.0, from.1, "Thursday");
    let cut = ui::cuts(p.next());
    let zones = Zones {
        pictures: &[],
        cut: &cut,
    };
    p.first(&zones);
    (
        p.advance(|app| clock(app, to.0, to.1, "Thursday"), &zones),
        cut[0],
    )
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

pub fn a_failure_is_one_gc16_of_its_row() -> Result<(), String> {
    let mut p = pipeline(View::Cooking);
    let zones = Zones::default();
    p.first(&zones);
    let rules = failed();
    let sent = p.advance(|app| ui::cooking_frame::show(app, None, &rules), &zones);
    let bleed = 2 * ui::INK_BLEED;
    let grown = Rect::new(
        FAILURE.x - bleed,
        FAILURE.y - bleed,
        FAILURE.w + 2 * bleed,
        FAILURE.h + bleed,
    );
    eq(sent.len(), 1)?;
    eq(
        (sent[0].waveform, grown.holds(sent[0].area)),
        (Waveform::Gc16, true),
    )
}

/// The Cook widget alone at the margins, 404 x 224, its tap passed on to `App.tapped`.
fn cook() -> (Surface, ui::App) {
    let (surface, app) = sized(View::SizedWidgets, (404, 224));
    app.set_probe_widget(WidgetKind::Cook);
    let weak = app.as_weak();
    app.global::<PageEvents>()
        .on_open_cooking(move || weak.unwrap().invoke_tapped("cook".into()));
    (surface, app)
}

pub fn the_cook_widget_keeps_to_its_slot_and_its_tap_box_is_the_slot() -> Result<(), String> {
    let (surface, app) = cook();
    let button = ui::controls(&app)[0];
    eq(button.drawn, Rect::new(32 + 146, 32, 112, 112))?;
    eq(
        (button.tap.x, button.tap.right(), button.tap.bottom()),
        (32, 32 + 404, 32 + 224),
    )?;
    // The failure is the slot's last row, in its words, and changes nothing above it.
    let before = page(&surface);
    ui::cooking_frame::show(&app, None, &failed());
    eq(
        app.global::<Cooking>().get_failure().as_str(),
        "Cookbook failed",
    )?;
    let after = page(&surface);
    let changed = after.changed_from(&before).ok_or("no failure drawn")?;
    eq(Rect::new(32, 32 + 224 - 56, 404, 56).holds(changed), true)?;
    ink_inside(&after, SLOT).map(|_| ())?;
    // In a slot of the dashboard the tap box goes on by the slot's reach.
    use slint::Model;
    let (_surface, app) = show(View::Dashboard);
    app.get_widgets().set_row_data(8, WidgetKind::Cook);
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

pub fn a_press_on_cook_inks_the_circle_and_a_release_asks_for_the_page() -> Result<(), String> {
    let drawn = ui::controls(&cook().1)[0].drawn;
    let circle = pressed_in(cook, "cook", centre(drawn), drawn)?.look;
    let ink = circle.grey.iter().filter(|&&g| g == 0).count();
    eq(ink * 4 > circle.grey.len(), true)
}

pub fn a_waiting_cook_button_is_inked_and_takes_no_press() -> Result<(), String> {
    let (surface, app) = cook();
    let drawn = ui::controls(&app)[0].drawn;
    let taps = crate::taps_of(&app);
    let (mut rules, mut actions) = (Rules::default(), Actions::default());
    rules.tap(Page::Picker, None, &mut actions, Instant::now());
    ui::cooking_frame::show(&app, None, &rules);
    eq(ui::controls(&app).len(), 0)?;
    let waiting = page(&surface);
    let circle = waiting.crop(drawn);
    let ink = circle.grey.iter().filter(|&&g| g == 0).count();
    eq(ink * 3 > circle.grey.len(), true)?;
    let at = centre(drawn);
    surface.press(at.0, at.1);
    surface.release(at.0, at.1);
    eq((taps.borrow().len(), page(&surface) == waiting), (0, true))
}

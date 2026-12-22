//! The cooking pages' frame and the Cook button, drawn: where each part is, that ink is only
//! where the view says, that a minute is DU and a failure a GC16 of its row alone.

use golden::{Image, eq, golden};
use render::{E1003, Rect, Surface, Waveform, Zones};
use slint::ComponentHandle;
use ui::cooking_frame::{Failure, Frame, show_clock};
use ui::dashboard::ClockText;
use ui::{Cooking, View, WidgetKind};

use crate::looks::pipeline;
use crate::{centre, ink_inside, page, show, sized};

/// The side column's boxes, and the main area, in px.
const FAILURE: Rect = Rect::new(1436, 1316, 404, 56);
const MAIN: Rect = Rect::new(32, 184, 1340, 1188);
const BAND: Rect = Rect::new(1436, 32, 304, 128);
const DAYS: Rect = Rect::new(1436, 184, 404, 104);
/// The Cook widget's slot on the dashboard (Bottom 4), and in `sized` at the margins.
const BOTTOM_4: Rect = Rect::new(1436, 1148, 404, 224);
const SLOT: Rect = Rect::new(32, 32, 404, 224);

/// The frame with the gallery's sample words.
fn frame() -> (Surface, ui::App) {
    let (surface, app) = show(View::Cooking);
    ui::cooking_frame::show_sample(&app);
    (surface, app)
}

fn time(hours: &str, minutes: &str, weekday: &str, date: &str) -> ClockText {
    ClockText {
        time: format!("{hours}:{minutes}"),
        hours: hours.into(),
        separator: ":".into(),
        minutes: minutes.into(),
        widest_hours: "10".into(),
        widest_minutes: "08".into(),
        weekday: weekday.into(),
        date: date.into(),
    }
}

/// The page as the panel draws it: black and white where the app has cuts.
fn drawn(surface: &Surface, app: &ui::App) -> Image {
    let cut = ui::cuts(app);
    Image::of(&surface.render(&Zones {
        pictures: &[],
        cut: &cut,
    }))
}

/// `r` of `p`, with ink in it or an error.
fn ink_in(p: &Image, r: Rect) -> Result<Rect, String> {
    let ink = p.crop(r).ink().ok_or(format!("no ink in {r:?}"))?;
    Ok(Rect::new(r.x + ink.x, r.y + ink.y, ink.w, ink.h))
}

/// The gallery's page, the sample words in the frame.
pub fn cooking_golden() -> Result<(), String> {
    let (surface, app) = frame();
    golden!(drawn(&surface, &app), "cooking")
}

pub fn the_frame_s_places_are_the_design_s() -> Result<(), String> {
    let (_surface, app) = frame();
    let place = app.global::<ui::CookingPlace>();
    eq(
        [
            place.get_main_width(),
            place.get_side_x(),
            place.get_side_width(),
            place.get_weekday_y(),
            place.get_date_y(),
            place.get_failure_y(),
        ],
        [1340.0, 1436.0, 404.0, 184.0, 232.0, 1316.0],
    )
}

pub fn back_and_close_are_112_squares_in_the_header() -> Result<(), String> {
    let (_surface, app) = frame();
    let drawn: Vec<_> = ui::controls(&app).iter().map(|c| c.drawn).collect();
    eq(
        drawn,
        vec![Rect::new(32, 40, 112, 112), Rect::new(1756, 40, 112, 112)],
    )
}

pub fn the_header_s_tap_boxes_are_apart_and_hold_their_controls() -> Result<(), String> {
    let (_surface, app) = frame();
    let controls = ui::controls(&app);
    eq(controls[0].tap.intersects(&controls[1].tap), false)?;
    for c in &controls {
        eq(c.tap.holds(c.drawn), true)?;
    }
    Ok(())
}

pub fn the_title_starts_at_160_with_back_and_at_the_margin_without() -> Result<(), String> {
    let (surface, app) = frame();
    let title = Rect::new(144, 32, 1228, 128);
    let with = ink_in(&page(&surface), title)?;
    eq((160..=172).contains(&with.x), true)?;
    app.set_probe_enabled(false);
    let without = ink_in(&page(&surface), Rect::new(0, 32, 1372, 128))?;
    eq((32..=44).contains(&without.x), true)?;
    // Back goes with its control.
    eq(ui::controls(&app).len(), 1)
}

pub fn a_long_title_is_cut_inside_the_main_area() -> Result<(), String> {
    let (surface, app) = frame();
    app.set_probe_title("W".repeat(80).into());
    let ink = ink_in(&page(&surface), Rect::new(144, 32, 1228, 128))?;
    eq(ink.right() <= 1372 && ink.right() > 1300, true)
}

pub fn the_time_is_in_a_cut_in_the_band_and_black_and_white() -> Result<(), String> {
    let (surface, app) = frame();
    let cuts = ui::cuts(&app);
    eq(cuts.len(), 1)?;
    let cut = cuts[0];
    eq((cut.x, cut.y, cut.h), (1436, 32, 128))?;
    eq(BAND.holds(cut), true)?;
    let p = drawn(&surface, &app);
    eq(p.crop(cut).is_black_and_white(), true)?;
    eq(p.crop(cut).ink().is_some(), true)?;
    // Without the cut the digits are antialiased: the cut is what makes them black and white.
    eq(page(&surface).crop(cut).greys() > 0, true)
}

pub fn no_time_is_no_cut_and_no_ink_in_the_band() -> Result<(), String> {
    let (surface, app) = frame();
    show_clock(&app, &ClockText::default());
    eq(ui::cuts(&app), Vec::new())?;
    eq(page(&surface).crop(BAND).ink(), None)?;
    eq(page(&surface).crop(DAYS).ink(), None)
}

pub fn the_weekday_and_the_date_are_in_the_side_column_48_px_apart() -> Result<(), String> {
    let (surface, app) = frame();
    show_clock(&app, &time("9", "41", "HHH", ""));
    let weekday = ink_in(&page(&surface), DAYS)?;
    show_clock(&app, &time("9", "41", "HHH", "HHH"));
    let both = ink_in(&page(&surface), DAYS)?;
    eq(
        (
            weekday.x >= 1436,
            both.bottom().abs_diff(weekday.bottom() + 48) <= 1,
        ),
        (true, true),
    )
}

pub fn a_long_weekday_is_cut_inside_the_side_column() -> Result<(), String> {
    let (surface, app) = frame();
    let long = "W".repeat(40);
    show_clock(&app, &time("9", "41", &long, &long));
    let ink = ink_in(&page(&surface), Rect::new(1380, 184, 492, 104))?;
    eq(ink.x >= 1436 && ink.right() <= 1840, true)
}

pub fn with_no_clock_widget_the_time_stands_alone() -> Result<(), String> {
    let (surface, app) = frame();
    show_clock(&app, &time("9", "41", "", ""));
    let p = drawn(&surface, &app);
    eq(
        (p.crop(DAYS).ink(), p.crop(BAND).ink().is_some()),
        (None, true),
    )
}

/// The page drawn on a pipeline with the sample words, and what `minute` sends.
fn minute_sent(
    from: (&str, &str),
    to: (&str, &str),
) -> Result<(Rect, Vec<(Rect, Waveform)>), String> {
    let mut p = pipeline(View::Cooking);
    show_clock(p.next(), &time(from.0, from.1, "Thursday", "1 January"));
    let cut = ui::cuts(p.next());
    let zones = Zones {
        pictures: &[],
        cut: &cut,
    };
    p.first(&zones);
    show_clock(p.next(), &time(to.0, to.1, "Thursday", "1 January"));
    let cut = ui::cuts(p.next());
    let zones = Zones {
        pictures: &[],
        cut: &cut,
    };
    let sent = p.advance(|_| {}, &zones);
    let digits = cut[0].aligned(&E1003);
    Ok((
        digits,
        sent.into_iter().map(|u| (u.area, u.waveform)).collect(),
    ))
}

pub fn a_minute_is_one_du_update_inside_the_digits() -> Result<(), String> {
    let (digits, sent) = minute_sent(("9", "41"), ("9", "42"))?;
    eq(sent.len(), 1)?;
    eq(sent[0].1, Waveform::Du)?;
    eq(digits.holds(sent[0].0), true)
}

pub fn an_hour_that_adds_a_digit_is_du_inside_the_digits() -> Result<(), String> {
    for (from, to) in [(("9", "59"), ("10", "00")), (("1", "59"), ("2", "00"))] {
        let (digits, sent) = minute_sent(from, to)?;
        let ok = !sent.is_empty()
            && sent
                .iter()
                .all(|(a, w)| *w == Waveform::Du && digits.holds(*a));
        eq((from, ok), (from, true)).map_err(|e| format!("{sent:?}: {e}"))?;
    }
    Ok(())
}

pub fn a_minute_changes_no_pixel_outside_the_digits() -> Result<(), String> {
    let (surface, app) = frame();
    show_clock(&app, &time("9", "41", "Thursday", "1 January"));
    let before = drawn(&surface, &app);
    show_clock(&app, &time("9", "42", "Thursday", "1 January"));
    let after = drawn(&surface, &app);
    let changed = after
        .changed_from(&before)
        .ok_or("a minute changed nothing")?;
    eq(ui::cuts(&app)[0].holds(changed), true)
}

pub fn the_failure_row_is_the_side_column_s_last_56_px() -> Result<(), String> {
    for failure in [
        Failure::Cookbook,
        Failure::Recipe,
        Failure::Timer,
        Failure::NotDone,
    ] {
        let (surface, app) = frame();
        let mut row = Frame::new();
        row.raise(failure);
        row.apply(&app, None, false);
        let p = page(&surface);
        let ink = ink_inside(&p, FAILURE).map_err(|e| format!("{failure:?}: {e}"))?;
        // The icon, then the words with room to spare: nothing is elided.
        eq((ink.x < 4, ink.right() < 404 - 16), (true, true))?;
        eq(p.crop(Rect::new(1436, 1316, 40, 56)).ink().is_some(), true)?;
    }
    Ok(())
}

pub fn no_failure_is_no_ink_in_the_row() -> Result<(), String> {
    let (surface, app) = frame();
    Frame::new().apply(&app, None, false);
    eq(page(&surface).crop(FAILURE).ink(), None)
}

pub fn a_failure_in_a_longer_language_is_cut_inside_the_row() -> Result<(), String> {
    let (surface, app) = frame();
    app.global::<Cooking>().set_failure("W".repeat(60).into());
    let ink = ink_inside(&page(&surface), FAILURE)?;
    eq(ink.right() > 300, true)
}

pub fn a_failure_is_one_gc16_of_its_row_and_nothing_else_moves() -> Result<(), String> {
    let mut p = pipeline(View::Cooking);
    let zones = Zones::default();
    p.first(&zones);
    let mut row = Frame::new();
    row.raise(Failure::Recipe);
    let sent = p.advance(|app| row.apply(app, None, false), &zones);
    let bleed = 2 * ui::INK_BLEED;
    let grown = Rect::new(
        FAILURE.x - bleed,
        FAILURE.y - bleed,
        FAILURE.w + 2 * bleed,
        FAILURE.h + bleed,
    );
    eq(sent.is_empty(), false)?;
    for u in &sent {
        eq((u.waveform, grown.holds(u.area)), (Waveform::Gc16, true))?;
    }
    Ok(())
}

pub fn the_same_failure_twice_changes_nothing() -> Result<(), String> {
    let mut p = pipeline(View::Cooking);
    let zones = Zones::default();
    p.first(&zones);
    let mut row = Frame::new();
    row.raise(Failure::Timer);
    p.advance(|app| row.apply(app, None, false), &zones);
    eq(
        p.advance(|app| row.apply(app, None, false), &zones)
            .is_empty(),
        true,
    )?;
    row.clear();
    eq(
        p.advance(|app| row.apply(app, None, false), &zones)
            .is_empty(),
        false,
    )
}

pub fn the_main_area_is_1340_by_1188_and_clear_of_the_side_column() -> Result<(), String> {
    let (surface, _app) = frame();
    let p = page(&surface);
    // The gallery's ruled box is the area, whole.
    eq(ink_in(&p, Rect::new(0, 176, 1420, 1228))?, MAIN)?;
    eq(p.crop(Rect::new(1372, 160, 64, 1244)).ink(), None)?;
    Ok(())
}

pub fn the_gallery_shows_the_frame_with_its_sample_words() -> Result<(), String> {
    eq(
        ui::gallery::views()
            .iter()
            .any(|&(n, v)| n == "cooking" && v == View::Cooking),
        true,
    )?;
    let (_surface, app) = frame();
    let say = app.global::<Cooking>();
    eq(
        (
            say.get_hours().to_string(),
            say.get_rest().to_string(),
            say.get_failure().to_string(),
            say.get_pending(),
        ),
        ("9".into(), ":41".into(), "Cookbook failed".into(), false),
    )
}

/// The Cook widget alone at the margins, 404 x 224.
fn cook() -> (Surface, ui::App) {
    let (surface, app) = sized(View::SizedWidgets, (404, 224));
    app.set_probe_widget(WidgetKind::Cook);
    (surface, app)
}

pub fn the_cook_button_is_a_112_box_at_the_slot_s_top_middle() -> Result<(), String> {
    let (_surface, app) = cook();
    let controls = ui::controls(&app);
    eq(controls.len(), 1)?;
    eq(controls[0].drawn, Rect::new(32 + 146, 32, 112, 112))?;
    // The circle's ring is 88 across, in the middle of its box.
    let (surface, _app) = cook();
    let ink = ink_in(&page(&surface), controls[0].drawn)?;
    eq(
        (
            ink.w.abs_diff(88) <= 1,
            ink.h.abs_diff(88) <= 1,
            ink.x.abs_diff(32 + 146 + 12) <= 1,
        ),
        (true, true, true),
    )
}

pub fn the_cook_word_is_under_the_circle_and_centred() -> Result<(), String> {
    let (surface, _app) = cook();
    let word = Rect::new(32, 32 + 112, 404, 56);
    let ink = ink_inside(&page(&surface), word)?;
    let middle = i32::from(ink.x) + i32::from(ink.w) / 2;
    eq((middle - 202).abs() <= 3, true)
}

pub fn the_cook_widget_holds_its_ink_inside_the_slot() -> Result<(), String> {
    let (surface, _app) = cook();
    ink_inside(&page(&surface), SLOT).map(|_| ())
}

pub fn the_cook_tap_box_reaches_the_slot_s_sides_and_its_word() -> Result<(), String> {
    let (_surface, app) = cook();
    let c = &ui::controls(&app)[0];
    // From the slot's left to its right, and down over the word; the top is cut by the screen.
    eq(
        (c.tap.x, c.tap.right(), c.tap.bottom()),
        (32, 32 + 404, 32 + 112 + 56),
    )
}

pub fn a_press_on_cook_inks_the_circle_and_a_release_taps() -> Result<(), String> {
    let (surface, app) = cook();
    let taps = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = taps.clone();
    app.global::<Cooking>()
        .on_tapped(move || seen.set(seen.get() + 1));
    let drawn_box = ui::controls(&app)[0].drawn;
    let at = centre(drawn_box);
    let before = page(&surface);
    surface.press(at.0, at.1);
    let cut = [drawn_box];
    let down = Image::of(&surface.render(&Zones {
        pictures: &[],
        cut: &cut,
    }));
    let changed = down
        .changed_from(&before)
        .ok_or("the press changed nothing")?;
    eq(
        (
            drawn_box.holds(changed),
            down.crop(drawn_box).is_black_and_white(),
            taps.get(),
        ),
        (true, true, 0),
    )?;
    let circle = down.crop(drawn_box);
    eq(
        circle.grey.iter().filter(|&&g| g == 0).count() * 2 > circle.grey.len() / 2,
        true,
    )?;
    surface.release(at.0, at.1);
    eq(&page(&surface), &before)?;
    eq(taps.get(), 1)
}

pub fn a_waiting_cook_button_is_inked_and_takes_no_press() -> Result<(), String> {
    let (surface, app) = cook();
    let drawn_box = ui::controls(&app)[0].drawn;
    let normal = page(&surface);
    Frame::new().apply(&app, None, true);
    eq(ui::controls(&app).len(), 0)?;
    let waiting = page(&surface);
    let changed = waiting
        .changed_from(&normal)
        .ok_or("waiting changed nothing")?;
    eq(drawn_box.holds(changed), true)?;
    // The ring is filled: its top is ink and the box's corner paper, and a third of the box is ink.
    let circle = waiting.crop(drawn_box);
    eq((circle.at(56, 14), circle.at(2, 2)), (0, 255))?;
    eq(
        circle.grey.iter().filter(|&&g| g == 0).count() * 3 > circle.grey.len(),
        true,
    )?;
    let taps = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = taps.clone();
    app.global::<Cooking>()
        .on_tapped(move || seen.set(seen.get() + 1));
    let at = centre(drawn_box);
    surface.press(at.0, at.1);
    surface.release(at.0, at.1);
    eq((taps.get(), page(&surface) == waiting), (0, true))
}

pub fn the_cook_failure_row_is_the_slot_s_last_row_and_leaves_the_button_alone()
-> Result<(), String> {
    let (surface, app) = cook();
    let before = page(&surface);
    let mut row = Frame::new();
    row.raise(Failure::Cookbook);
    row.apply(&app, None, false);
    let after = page(&surface);
    let changed = after.changed_from(&before).ok_or("no failure drawn")?;
    let last = Rect::new(32, 32 + 224 - 56, 404, 56);
    eq(last.holds(changed), true)?;
    ink_inside(&after, SLOT).map(|_| ())
}

pub fn the_cook_widget_draws_in_the_bottom_right_slot_and_its_control_stays_in_it()
-> Result<(), String> {
    use slint::Model;
    let (surface, app) = show(View::Dashboard);
    app.get_widgets().set_row_data(8, WidgetKind::Cook);
    let controls = ui::controls(&app);
    eq(controls.len(), 1)?;
    eq(BOTTOM_4.holds(controls[0].drawn), true)?;
    // Its tap box reaches half the gap above the slot, and never into a neighbour's slot.
    eq(
        controls[0].tap.x >= BOTTOM_4.x && controls[0].tap.right() <= BOTTOM_4.right(),
        true,
    )?;
    eq(controls[0].tap.y >= BOTTOM_4.y - 32, true)?;
    ink_inside(&page(&surface), BOTTOM_4).map(|_| ())
}

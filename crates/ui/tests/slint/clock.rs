use golden::{Image, eq};
use protocol::{DashState, UtcMillis};
use render::{E1003, Rect, Surface, Waveform, Zones};
use slint::ComponentHandle;
use ui::View;
use ui::dashboard::{Seen, sample_state};

use crate::dashboard::slots;
use crate::looks::pipeline;
use crate::{Kept, MARGIN, ink_inside, page, say, show, whole};

/// The Display digits' right side bearings, in 1000ths of the 192 px size, for 0 to 9.
const BEARINGS: [f32; 10] = [44.0, 72.0, 47.0, 49.0, 24.0, 42.0, 40.0, 65.0, 50.0, 43.0];

/// The sample home `minute` minutes into its first day.
pub fn seen<'a>(home: &'a DashState<'a>, minute: i64) -> Seen<'a> {
    Seen {
        state: Some(home),
        now: Some(UtcMillis(minute * 60_000)),
        offline: false,
        updating: false,
        pulling: false,
        battery: None,
    }
}

/// The dashboard, and what its clock needs to say the sample home's minutes.
struct Desk {
    surface: Surface,
    app: ui::App,
    kept: Kept,
}

fn desk() -> Desk {
    let (surface, app) = show(View::Dashboard);
    let kept = Kept::new(&app);
    Desk { surface, app, kept }
}

impl Desk {
    /// Says the sample home `minute` minutes into its first day.
    fn at(&mut self, minute: i64) {
        say(&self.app, &seen(&sample_state(), minute), &mut self.kept);
    }

    /// Says these texts as the 12-hour home would: the hours and minutes, with a colon.
    fn texts(&self, hours: &str, minutes: &str, weekday: &str, date: &str) {
        let shown = self.app.global::<ui::ClockText>();
        shown.set_hours(hours.into());
        shown.set_rest(format!(":{minutes}").into());
        shown.set_hours_width(self.app.display_width("10"));
        shown.set_rest_width(self.app.display_width(":08"));
        shown.set_weekday(weekday.into());
        shown.set_date(date.into());
    }

    fn slot(&self) -> Rect {
        slots(&self.app)[0]
    }

    /// The page, drawn as the panel draws it: black and white where the clock says so.
    fn page(&self) -> Image {
        let cut = ui::cuts(&self.app);
        let zones = Zones {
            pictures: &[],
            cut: &cut,
        };
        Image::of(&self.surface.render(&zones))
    }

    /// Where the time's block ends, in px from the slot's left, up to a whole pixel.
    fn time_end(&self) -> u16 {
        block(self).2
    }

    /// The slot's part where the names are, clear of the digits' cut.
    fn names(&self) -> Rect {
        let (slot, end) = (self.slot(), self.time_end());
        Rect::new(slot.x + end + 16, slot.y, slot.w - end - 16, slot.h)
    }

    /// The ink of `p` in `r`, relative to the slot. None when the slot holds a stand-in, whose
    /// outline spans it; the clock has none.
    fn ink(&self, p: &Image, r: Rect) -> Option<Rect> {
        let slot = self.slot();
        if p.crop(slot).ink()?.w == slot.w {
            return None;
        }
        let ink = p.crop(r).ink()?;
        Some(Rect::new(
            r.x + ink.x - slot.x,
            r.y + ink.y - slot.y,
            ink.w,
            ink.h,
        ))
    }
}

/// The time block's parts as the clock has them set, in px from the slot's left: where the
/// hours end and the separator starts, where the minutes start, and where the block ends.
fn block(d: &Desk) -> (u16, u16, u16) {
    let shown = d.app.global::<ui::ClockText>();
    let hours = shown.get_hours_width();
    let start = hours + d.app.display_width(":");
    let end = hours + shown.get_rest_width();
    (hours.ceil() as u16, start.ceil() as u16, end.ceil() as u16)
}

pub fn the_digits_touch_the_slot_s_top_and_stay_inside_it() -> Result<(), String> {
    let d = desk();
    d.texts("8", "08", "", "");
    // Drawn as Slint does, before the cut turns the round tops' faint first row white: rows 0
    // to 146 of the 152 px slot, and the five spare are below.
    let p = page(&d.surface);
    let ink = d.ink(&p, d.slot()).ok_or("no digits")?;
    eq((ink.y, ink.bottom()), (0, 147))?;
    ink_inside(&p, d.slot()).map(|_| ())
}

pub fn the_digits_are_black_and_white_and_the_names_are_not() -> Result<(), String> {
    let mut d = desk();
    d.at(9 * 60 + 41);
    let (slot, end) = (d.slot(), d.time_end());
    let digits = Rect::new(slot.x, slot.y, end + 16, slot.h);
    eq(ui::cuts(&d.app), vec![digits])?;
    let p = d.page();
    eq(p.crop(digits).is_black_and_white(), true)?;
    eq(p.crop(digits).ink().is_some(), true)?;
    eq(p.crop(d.names()).greys() > 0, true)?;
    // Without the cut the digits are antialiased: the cut is what makes them black and white.
    eq(page(&d.surface).crop(digits).greys() > 0, true)
}

/// The names' ink starts 32 px after the time's block, give or take the capital's side bearing.
pub fn the_names_sit_32_px_after_the_block() -> Result<(), String> {
    let mut d = desk();
    for minute in [9 * 60 + 41, 13 * 60 + 5, 22 * 60 + 8] {
        d.at(minute);
        let time = ui::clock::time(sample_state().locale.as_ref(), minute as u16);
        let ink = d.ink(&d.page(), d.names()).ok_or("no names")?;
        let beside = ink.x - d.time_end();
        if !(32..=34).contains(&beside) {
            return Err(format!("{time}: the names' ink is {beside} px after it"));
        }
    }
    Ok(())
}

/// The names part of the page at `minute`, and the digits' ink, relative to the slot.
/// The page is as Slint draws it: the cut would turn a faint last column white.
fn minute_page(d: &mut Desk, minute: i64) -> Result<(Image, Rect), String> {
    d.at(minute);
    let (p, slot, names) = (page(&d.surface), d.slot(), d.names());
    let left = Rect::new(slot.x, slot.y, names.x - slot.x, slot.h);
    let time = d.ink(&p, left).ok_or("no digits")?;
    Ok((p.crop(names), time))
}

pub fn the_names_stay_as_the_minutes_change() -> Result<(), String> {
    let mut d = desk();
    let (first, _) = minute_page(&mut d, 8 * 60)?;
    let mut starts = std::collections::BTreeSet::new();
    for minute in 8 * 60..10 * 60 {
        let (names, time) = minute_page(&mut d, minute)?;
        eq(&names, &first)?;
        starts.insert(time.right());
    }
    // The time's right edge moves with the minutes it has.
    eq(starts.len() > 3, true)
}

/// The hours end at the separator at every minute, with one digit and with two.
pub fn the_hours_end_at_the_separator_at_every_minute() -> Result<(), String> {
    let mut d = desk();
    for minute in (8 * 60..10 * 60).chain(10 * 60..13 * 60).step_by(7) {
        d.at(minute);
        let (slot, (hours_end, ..)) = (d.slot(), block(&d));
        let hours = Rect::new(slot.x, slot.y, hours_end, slot.h);
        let ink = d.ink(&page(&d.surface), hours).ok_or("no hours")?;
        let shown = d.app.global::<ui::ClockText>().get_hours();
        let last = shown.chars().last().and_then(|c| c.to_digit(10)).unwrap();
        // The ink stops short of the advance by the last digit's side bearing, and the
        // advance of the text ends 2 px of tracking after the last digit's.
        let edge = f32::from(ink.right()) + BEARINGS[last as usize] * 0.192 - 2.0;
        let want = f32::from(hours_end);
        if (edge - want).abs() > 1.5 {
            return Err(format!("{shown}: ends at {edge}, the separator at {want}"));
        }
    }
    Ok(())
}

pub fn the_names_do_not_move_when_the_digit_count_changes() -> Result<(), String> {
    let mut d = desk();
    let mut names = |minute| -> Result<u16, String> {
        d.at(minute);
        Ok(d.ink(&d.page(), d.names()).ok_or("no names")?.x)
    };
    eq(names(9 * 60 + 59)?, names(10 * 60)?)
}

pub fn the_weekday_s_capitals_are_level_with_the_digits_cap_line() -> Result<(), String> {
    let d = desk();
    d.texts("8", "08", "HHH", "");
    // The digits' round tops are at row 0 and their cap line 2 px under.
    let ink = d.ink(&d.page(), d.names()).ok_or("no weekday")?;
    eq(ink.y.abs_diff(2) <= 1, true)
}

pub fn the_date_s_baseline_is_48_px_under_the_weekday_s() -> Result<(), String> {
    let d = desk();
    d.texts("8", "08", "HHH", "");
    let weekday = d.ink(&d.page(), d.names()).ok_or("no weekday")?;
    d.texts("8", "08", "HHH", "HHH");
    let both = d.ink(&d.page(), d.names()).ok_or("no date")?;
    eq(both.bottom().abs_diff(weekday.bottom() + 48) <= 1, true)
}

pub fn the_names_end_inside_the_slot() -> Result<(), String> {
    let d = desk();
    let long = "W".repeat(40);
    d.texts("8", "08", &long, &long);
    let p = d.page();
    ink_inside(&p, d.slot())?;
    let ink = d.ink(&p, d.names()).ok_or("no names")?;
    // Cut short with an ellipsis, near the slot's edge.
    eq(ink.right() > d.slot().w - 100, true)
}

pub fn a_device_not_set_up_draws_nothing_in_top_1() -> Result<(), String> {
    let d = desk();
    eq(d.page().crop(d.slot()).ink(), None)?;
    eq(ui::cuts(&d.app), Vec::new())
}

pub fn top_1_shows_the_clock_top_2_the_weather_and_the_rest_stand_in() -> Result<(), String> {
    eq(ui::slots::Layout::FRESH.widgets[0], ui::WidgetKind::Clock)?;
    let d = desk();
    // A new app says what a device that is not set up does, and no sample.
    let (said, mut kept) = (d.app.global::<ui::ClockText>(), Kept::new(&d.app));
    let unset = ui::dashboard::clock_text(&Seen::default(), &mut kept.widest);
    eq(
        (
            said.get_hours(),
            said.get_rest(),
            said.get_hours_width(),
            said.get_rest_width(),
            said.get_weekday(),
            said.get_date(),
        ),
        (
            unset.hours.into(),
            "".into(),
            0.0,
            0.0,
            unset.weekday.into(),
            unset.date.into(),
        ),
    )?;
    ui::dashboard::Sample::new(&d.app).show(&d.app, ui::dashboard::SAMPLE_MINUTE);
    let (p, slots) = (d.page(), slots(&d.app));
    eq(slots[0], Rect::new(MARGIN, MARGIN, 1184, 152))?;
    // The clock has no outline: its ink is its own, inside the slot and short of its edges.
    let ink = ink_inside(&p, slots[0])?;
    eq(ink.w < slots[0].w - 100, true)?;
    eq(d.ink(&p, d.names()).is_some(), true)?;
    // The weather and the calendar in Middle 1 have no outline either; the other slots hold a
    // stand-in, which is its outline.
    ink_inside(&p, slots[1])?;
    ink_inside(&p, slots[2])?;
    for s in &slots[3..] {
        eq(ink_inside(&p, *s)?, whole(*s))?;
    }
    Ok(())
}

/// `home` with the clock alone, for a test of what the clock sends.
pub fn clock_only(mut home: DashState<'static>) -> DashState<'static> {
    let clock = home.slots.iter().next().expect("the sample has a clock");
    home.slots = vec![clock].into();
    home
}

/// What the dashboard sends when `home`'s clock goes from minute `from` to `to`, the digits
/// cut: each update's area, grown by two bleeds, clears the slots with no widget of the
/// clock's, and Top 2 and Middle 1 unless the weather and the calendar move too.
fn sent(
    home: &DashState<'static>,
    from: i64,
    to: i64,
    day_moves: bool,
) -> Result<Vec<(Rect, Waveform)>, String> {
    let mut p = pipeline(View::Dashboard);
    let mut kept = Kept::new(p.next());
    say(p.next(), &seen(home, from), &mut kept);
    let cut = ui::cuts(p.next());
    let zones = Zones {
        pictures: &[],
        cut: &cut,
    };
    p.first(&zones);
    let before = Image::of(p.shown());
    let updates = p.advance(|app| say(app, &seen(home, to), &mut kept), &zones);
    eq(updates.is_empty(), false)?;
    let slots = slots(p.next());
    // When the day moves, the clock's names and the calendar are one update, as wide as the
    // names reach, which passes over Middle 2's top left. Middle 2 is not asked to stay clear
    // of the update, but its pixels are the same after it.
    let others = &slots[if day_moves { 4 } else { 1 }..];
    if day_moves {
        let middle_2 = slots[3];
        eq(
            Image::of(p.shown()).crop(middle_2) == before.crop(middle_2),
            true,
        )
        .map_err(|e| format!("Middle 2 changed: {e}"))?;
    }
    let bleed = 2 * ui::INK_BLEED;
    // The calendar's rows that the new day removes make Slint's dirty region too coarse to keep
    // out of the other slots, and the pipeline then sends the whole screen.
    for u in updates
        .iter()
        .filter(|u| !(day_moves && u.area == E1003.screen()))
    {
        let grown = Rect::new(
            u.area.x.saturating_sub(bleed),
            u.area.y.saturating_sub(bleed),
            u.area.w + 2 * bleed,
            u.area.h + 2 * bleed,
        );
        for other in others {
            if grown.intersects(other) {
                return Err(format!("{:?} reaches {other:?}", u.area));
            }
        }
    }
    Ok(updates.into_iter().map(|u| (u.area, u.waveform)).collect())
}

/// The same time on the next day: only the clock's names change, and they are grey. The
/// weather's and the calendar's today move with the day, each in its own slot.
pub fn a_new_day_redraws_only_the_clock_the_weather_and_the_calendar() -> Result<(), String> {
    let sent = sent(&sample_state(), 9 * 60 + 41, 33 * 60 + 41, true)?;
    let mut d = desk();
    d.at(9 * 60 + 41);
    let (slot, names) = (d.slot(), d.names());
    let region = Rect::new(names.x - 4, slot.y, names.w + 4, slot.h);
    let (top_2, middle_1) = (slots(&d.app)[1], slots(&d.app)[2]);
    let b = ui::INK_BLEED;
    let reach = |s: Rect| Rect::new(s.x - b, s.y - b, s.w + 2 * b, s.h + 2 * b);
    // The calendar's update may join the clock's names in one area, which holds both.
    let joined = Rect::new(
        region.x.min(reach(middle_1).x),
        region.y,
        region.right().max(reach(middle_1).right()) - region.x.min(reach(middle_1).x),
        reach(middle_1).bottom() - region.y,
    );
    // The whole screen is one update, which holds everything the day moves.
    if sent.iter().any(|(area, _)| *area == E1003.screen()) {
        return eq(sent.iter().all(|(_, w)| *w == Waveform::Gc16), true);
    }
    let mut moved = [0, 0];
    for (area, waveform) in &sent {
        eq(waveform, &Waveform::Gc16)?;
        if area.intersects(&top_2) {
            moved[0] += 1;
            eq(reach(top_2).holds(area.aligned(&render::E1003)), true)
                .map_err(|e| format!("{area:?} leaves Top 2: {e}"))?;
        } else if area.intersects(&middle_1) {
            moved[1] += 1;
            eq(joined.holds(area.aligned(&render::E1003)), true)
                .map_err(|e| format!("{area:?} leaves Middle 1 and the names: {e}"))?;
        } else {
            eq(region.holds(*area), true)?;
        }
    }
    eq(moved.map(|n| n > 0), [true, true])
}

pub fn the_clock_s_boxes_stay_clear_of_the_other_slots() -> Result<(), String> {
    // Midnight changes the time and both names; 9:41 to 9:42 only the time.
    let home = clock_only(sample_state());
    sent(&home, 23 * 60 + 59, 24 * 60, false)?;
    sent(&home, 9 * 60 + 41, 9 * 60 + 42, false)?;
    sent(&home, 9 * 60 + 59, 10 * 60, false)?;
    // With the weather showing, a minute that does not change it still stays out of Top 2.
    let full = sample_state();
    sent(&full, 9 * 60 + 41, 9 * 60 + 42, false)?;
    sent(&full, 9 * 60 + 59, 10 * 60, false).map(|_| ())
}

/// A pipeline on the dashboard with the app's cuts, saying the sample home's minutes.
struct Ticker {
    p: render::Pipeline<ui::App>,
    kept: Kept,
    home: DashState<'static>,
}

impl Ticker {
    /// Shows `home` at `minute`; the first page is drawn.
    fn new(home: DashState<'static>, minute: i64) -> Self {
        let p = pipeline(View::Dashboard);
        let mut kept = Kept::new(p.next());
        say(p.next(), &seen(&home, minute), &mut kept);
        let mut t = Ticker { p, kept, home };
        let cut = ui::cuts(t.p.next());
        t.p.first(&Zones {
            pictures: &[],
            cut: &cut,
        });
        t
    }

    /// Says `minute`; what it sends.
    fn to(&mut self, minute: i64) -> Vec<(Rect, Waveform)> {
        let Ticker { p, kept, home } = self;
        // The runner asks for the cuts after the change, as here.
        say(p.next(), &seen(home, minute), kept);
        let cut = ui::cuts(p.next());
        let zones = Zones {
            pictures: &[],
            cut: &cut,
        };
        let sent = p.advance(|_| {}, &zones);
        sent.into_iter().map(|u| (u.area, u.waveform)).collect()
    }

    /// The digits' cut zone as the panel updates it: on the grid.
    fn digits(&self) -> Rect {
        ui::cuts(self.p.next())[0].aligned(&render::E1003)
    }
}

/// `sample_state` with a 24-hour clock, `{H}:{mm}`.
fn twenty_four() -> DashState<'static> {
    let mut home = sample_state();
    let locale = home.locale.as_mut().unwrap();
    locale.time.pattern = "{H}:{mm}";
    locale.time.clock.hours = protocol::HourFormat::H;
    home
}

const H: i64 = 60;

pub fn a_minute_is_one_du_update_inside_the_digits() -> Result<(), String> {
    let mut t = Ticker::new(sample_state(), 9 * H + 41);
    let digits = t.digits();
    let sent = t.to(9 * H + 42);
    eq(sent.len(), 1)?;
    eq(sent[0].1, Waveform::Du)?;
    eq(digits.holds(sent[0].0), true)
}

pub fn an_hour_of_minutes_is_sixty_du_updates() -> Result<(), String> {
    let mut t = Ticker::new(sample_state(), 2 * H);
    let digits = t.digits();
    for minute in 2 * H + 1..=3 * H {
        let sent = t.to(minute);
        // The hour's change adds an update for the hours, apart from the minutes'.
        let most = if minute == 3 * H { 2 } else { 1 };
        let ok = (1..=most).contains(&sent.len())
            && sent
                .iter()
                .all(|(a, w)| *w == Waveform::Du && digits.holds(*a));
        if !ok {
            return Err(format!("minute {minute}: {sent:?}"));
        }
    }
    Ok(())
}

/// A change of the hours' width is still DU inside the cut, for the names stay where they are.
pub fn a_minute_that_changes_the_width_is_still_du() -> Result<(), String> {
    // 1:59 to 2:00: the 1 is narrower than the 2.
    let mut t = Ticker::new(sample_state(), H + 59);
    let digits = t.digits();
    let sent = t.to(2 * H);
    eq(
        !sent.is_empty()
            && sent
                .iter()
                .all(|s| s.1 == Waveform::Du && digits.holds(s.0)),
        true,
    )
    .map_err(|e| format!("{sent:?}: {e}"))?;
    // The same in 24-hour; 9:59 to 10:00 adds a digit to the hours.
    for (from, to) in [(11 * H + 59, 12 * H), (9 * H + 59, 10 * H)] {
        let mut t = Ticker::new(twenty_four(), from);
        let digits = t.digits();
        let sent = t.to(to);
        eq(
            !sent.is_empty()
                && sent
                    .iter()
                    .all(|s| s.1 == Waveform::Du && digits.holds(s.0)),
            true,
        )
        .map_err(|e| format!("{from} to {to}: {sent:?}: {e}"))?;
    }
    Ok(())
}

/// What midnight sends in `home`: one DU update over the hours and the minutes, the separator
/// between them unchanged, and one GC16 over the day's names, which start 32 px after the
/// block. With a 12 px bleed the two do not merge.
fn midnight_in(home: DashState<'static>) -> Result<(), String> {
    let mut t = Ticker::new(home, 23 * H + 59);
    let (cut, slot) = (t.digits(), slots(t.p.next())[0]);
    let sent = t.to(24 * H);
    eq(
        sent.iter().map(|s| s.1).collect::<Vec<_>>(),
        vec![Waveform::Du, Waveform::Gc16],
    )?;
    let (digits, names) = (sent[0].0, sent[1].0);
    eq(
        (
            cut.holds(digits),
            digits.x <= cut.x + cut.w / 4,
            digits.right() >= cut.right() - cut.w / 4,
            slot.holds(names),
            names.x >= cut.right(),
        ),
        (true, true, true, true, true),
    )
}

pub fn midnight_is_du_over_the_digits_and_gc16_over_the_names() -> Result<(), String> {
    midnight_in(clock_only(sample_state()))
}

/// 23:59 to 0:00 in 24-hour with no leading zero drops a hours digit: the block is fixed, so
/// the names stay and the update is the same as with a leading zero.
pub fn midnight_without_a_leading_zero_is_still_du_over_the_digits() -> Result<(), String> {
    midnight_in(clock_only(twenty_four()))
}

pub fn ten_o_clock_is_one_du_update_and_leaves_no_grey_in_the_cut() -> Result<(), String> {
    // The hours gain a digit and the names stay: a flash is for what the cut does not hold.
    let mut t = Ticker::new(sample_state(), 9 * H + 59);
    let sent = t.to(10 * H);
    eq(sent.len(), 1).map_err(|e| format!("{sent:?}: {e}"))?;
    eq(
        sent.iter()
            .all(|s| s.1 == Waveform::Du && t.digits().holds(s.0)),
        true,
    )?;
    let shown = Image::of(t.p.shown());
    eq(shown.crop(t.digits()).is_black_and_white(), true)
}

/// Drawn from nothing at `minute`, as the panel's first page.
fn fresh_at(home: DashState<'static>, minute: i64) -> Image {
    let t = Ticker::new(home, minute);
    Image::of(t.p.shown())
}

pub fn the_frame_after_many_minutes_equals_a_fresh_render() -> Result<(), String> {
    // From 8:00 across 10:00, 12:00 and 1:00, then past midnight.
    let mut t = Ticker::new(sample_state(), 8 * H);
    let mut minutes: Vec<i64> = (8 * H + 1..=13 * H + 5).collect();
    minutes.extend(23 * H + 55..=24 * H + 5);
    for minute in minutes {
        t.to(minute);
    }
    eq(
        Image::of(t.p.shown()) == fresh_at(sample_state(), 24 * H + 5),
        true,
    )
}

/// The ink of the separator at `minute`, relative to the slot.
fn separator_ink(d: &mut Desk, minute: i64) -> Result<Rect, String> {
    d.at(minute);
    let (slot, (hours_end, minutes_start, _)) = (d.slot(), block(d));
    let between = Rect::new(
        slot.x + hours_end,
        slot.y,
        minutes_start - hours_end,
        slot.h,
    );
    d.ink(&page(&d.surface), between)
        .ok_or_else(|| format!("minute {minute}: no separator"))
}

pub fn the_separator_does_not_move_as_the_minutes_change() -> Result<(), String> {
    let mut d = desk();
    let first = separator_ink(&mut d, 9 * H)?;
    // Every minute of 9 o'clock and of 10, which has another digit count.
    for minute in 9 * H..11 * H {
        eq(separator_ink(&mut d, minute)?, first).map_err(|e| format!("minute {minute}: {e}"))?;
    }
    Ok(())
}

pub fn the_hours_do_not_move_as_the_minutes_change() -> Result<(), String> {
    let mut d = desk();
    for hour in [9, 10, 12] {
        let mut first = None;
        for minute in hour * H..(hour + 1) * H {
            d.at(minute);
            let (slot, (hours_end, ..)) = (d.slot(), block(&d));
            let hours = page(&d.surface).crop(Rect::new(slot.x, slot.y, hours_end, slot.h));
            match &first {
                None => first = Some(hours),
                Some(first) => eq(&hours, first).map_err(|e| format!("minute {minute}: {e}"))?,
            }
        }
    }
    Ok(())
}

pub fn a_minute_redraws_only_the_minute_digits() -> Result<(), String> {
    let mut t = Ticker::new(sample_state(), 9 * H + 41);
    let mut d = desk();
    d.at(9 * H + 41);
    let (slot, (_, minutes_start, _)) = (d.slot(), block(&d));
    let minutes = slot.x + minutes_start;
    // One digit changes: its area is right of the minutes' start by about the first digit.
    let one = t.to(9 * H + 42);
    eq(one.len(), 1)?;
    let (one_area, waveform) = one[0];
    eq(waveform, Waveform::Du)?;
    eq(one_area.x >= minutes + 100, true).map_err(|e| format!("{one_area:?}: {e}"))?;
    // Both change: the minutes only.
    let both = t.to(9 * H + 50);
    eq(both.len(), 1)?;
    eq(both[0].0.x >= minutes - 4, true).map_err(|e| format!("{:?}: {e}", both[0].0))?;
    eq(both[0].0.x < one_area.x, true)?;
    // The hours change with the minutes: the hours and the minutes are separate updates, and
    // the minutes' is right of the separator.
    let hour = t.to(10 * H);
    eq(hour.iter().all(|u| u.1 == Waveform::Du), true)?;
    eq(hour.iter().any(|u| u.0.x < minutes - 100), true)?;
    eq(hour.iter().any(|u| u.0.right() > minutes + 100), true)
}

/// Every time of a day, in each hour format, fits in the block the widest hours and minutes
/// make: the hours by their advance, and the minutes by theirs.
pub fn the_block_holds_the_widest_hours_and_minutes() -> Result<(), String> {
    let mut d = desk();
    for format in protocol::HourFormat::ALL {
        let mut home = sample_state();
        home.locale.as_mut().unwrap().time.clock.hours = format;
        let shown = d.app.global::<ui::ClockText>();
        for minute in 0..24 * H {
            say(&d.app, &seen(&home, minute), &mut d.kept);
            let width = |t: slint::SharedString| d.app.display_width(&t);
            let (hours, rest) = (shown.get_hours(), shown.get_rest());
            let tag = format!("{format:?} {hours}{rest}");
            if width(hours) > shown.get_hours_width() + 0.01 {
                return Err(format!("{tag}: the hours overflow"));
            }
            if width(rest) > shown.get_rest_width() + 0.01 {
                return Err(format!("{tag}: the separator and minutes overflow"));
            }
        }
    }
    Ok(())
}

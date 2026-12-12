use golden::{Image, eq};
use protocol::{DashState, UtcMillis};
use render::{Rect, Surface, Waveform, Zones};
use slint::ComponentHandle;
use ui::View;
use ui::clock::Widest;
use ui::dashboard::{Heard, Seen, sample_state, show as say};

use crate::dashboard::slots;
use crate::looks::pipeline;
use crate::{MARGIN, ink_inside, page, show, whole};

/// The Display digits' right side bearings, in 1000ths of the 192 px size, for 0 to 9.
const BEARINGS: [f32; 10] = [44.0, 72.0, 47.0, 49.0, 24.0, 42.0, 40.0, 65.0, 50.0, 43.0];

/// The sample home `minute` minutes into its first day, the add-on heard.
pub fn seen<'a>(home: &'a DashState<'a>, minute: i64) -> Seen<'a> {
    Seen {
        state: Some(home),
        heard: Heard::Online,
        last_heard: Some(UtcMillis(0)),
        now: Some(UtcMillis(minute * 60_000)),
    }
}

/// The dashboard, and what its clock needs to say the sample home's minutes.
struct Desk {
    surface: Surface,
    app: ui::App,
    widest: Widest,
}

fn desk() -> Desk {
    let (surface, app) = show(View::Dashboard);
    let widest = Widest::new(app.measure_clock_digits());
    Desk {
        surface,
        app,
        widest,
    }
}

impl Desk {
    /// Says the sample home `minute` minutes into its first day.
    fn at(&mut self, minute: i64) {
        say(&self.app, &seen(&sample_state(), minute), &mut self.widest);
    }

    /// Says these texts, as they are.
    fn texts(&self, time: &str, widest: &str, weekday: &str, date: &str) {
        let shown = self.app.global::<ui::ClockText>();
        shown.set_time(time.into());
        shown.set_widest(widest.into());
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

    /// Where the widest time ends, in px from the slot's left.
    fn time_end_exactly(&self) -> f32 {
        let widest = self.app.global::<ui::ClockText>().get_widest();
        self.app.display_width(&widest)
    }

    /// `time_end_exactly` up to a whole pixel.
    fn time_end(&self) -> u16 {
        self.time_end_exactly().ceil() as u16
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

pub fn the_digits_touch_the_slot_s_top_and_stay_inside_it() -> Result<(), String> {
    let d = desk();
    d.texts("8:08", "8:08", "", "");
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

/// The names' ink starts 32 px after the widest time, give or take the capital's side bearing.
pub fn the_names_sit_32_px_after_the_widest_time() -> Result<(), String> {
    let mut d = desk();
    for (minute, len) in [(9 * 60 + 41, 4), (13 * 60 + 5, 4), (22 * 60 + 8, 5)] {
        d.at(minute);
        let time = d.app.global::<ui::ClockText>().get_time();
        eq(time.chars().count(), len)?;
        let ink = d.ink(&d.page(), d.names()).ok_or("no names")?;
        let beside = ink.x - d.time_end();
        if !(32..=34).contains(&beside) {
            return Err(format!("{time}: the names' ink is {beside} px after it"));
        }
    }
    Ok(())
}

/// The names part of the page at `minute`, and the digits' ink in it, relative to the slot.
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
        starts.insert(time.x);
    }
    // The time's left edge moves with the digits it has.
    eq(starts.len() > 3, true)
}

/// The time ends where the widest time ends, at every minute with 4 characters and with 5.
pub fn the_time_ends_with_the_widest_at_every_minute() -> Result<(), String> {
    let mut d = desk();
    for minute in (8 * 60..10 * 60).chain(10 * 60..13 * 60) {
        let (_, time) = minute_page(&mut d, minute)?;
        let shown = d.app.global::<ui::ClockText>().get_time();
        let last = shown.chars().last().and_then(|c| c.to_digit(10)).unwrap();
        // The ink stops short of the advance by the last digit's side bearing, and the
        // advance of the text ends 2 px of tracking after the last digit's.
        let edge = f32::from(time.right()) + BEARINGS[last as usize] * 0.192 - 2.0;
        let want = d.time_end_exactly();
        if (edge - want).abs() > 1.0 {
            return Err(format!("{shown}: ends at {edge}, the widest at {want}"));
        }
    }
    Ok(())
}

pub fn the_names_move_when_the_digit_count_changes() -> Result<(), String> {
    let mut d = desk();
    let mut names = |minute| -> Result<(u16, u16), String> {
        d.at(minute);
        let ink = d.ink(&d.page(), d.names()).ok_or("no names")?;
        Ok((ink.x, d.time_end()))
    };
    let (nine, ten) = (names(9 * 60 + 59)?, names(10 * 60)?);
    eq(ten.0 > nine.0, true)?;
    eq((ten.0 - nine.0).abs_diff(ten.1 - nine.1) <= 1, true)
}

pub fn the_weekday_s_capitals_are_level_with_the_digits_cap_line() -> Result<(), String> {
    let d = desk();
    d.texts("8:08", "8:08", "HHH", "");
    // The digits' round tops are at row 0 and their cap line 2 px under.
    let ink = d.ink(&d.page(), d.names()).ok_or("no weekday")?;
    eq(ink.y.abs_diff(2) <= 1, true)
}

pub fn the_date_s_baseline_is_48_px_under_the_weekday_s() -> Result<(), String> {
    let d = desk();
    d.texts("8:08", "8:08", "HHH", "");
    let weekday = d.ink(&d.page(), d.names()).ok_or("no weekday")?;
    d.texts("8:08", "8:08", "HHH", "HHH");
    let both = d.ink(&d.page(), d.names()).ok_or("no date")?;
    eq(both.bottom().abs_diff(weekday.bottom() + 48) <= 1, true)
}

pub fn the_names_end_inside_the_slot() -> Result<(), String> {
    let d = desk();
    let long = "W".repeat(40);
    d.texts("8:08", "8:08", &long, &long);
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

pub fn top_1_shows_the_clock_and_the_rest_stand_in() -> Result<(), String> {
    eq(ui::dashboard::WIDGETS[0], ui::WidgetKind::Clock)?;
    let d = desk();
    // A new app says what a device that is not set up does, and no sample.
    let (said, mut widest) = (
        d.app.global::<ui::ClockText>(),
        Widest::new(d.app.measure_clock_digits()),
    );
    let unset = ui::dashboard::clock_text(&Seen::default(), &mut widest);
    eq(
        (
            said.get_time(),
            said.get_widest(),
            said.get_weekday(),
            said.get_date(),
        ),
        (
            unset.time.into(),
            unset.widest.into(),
            unset.weekday.into(),
            unset.date.into(),
        ),
    )?;
    ui::dashboard::show_sample(&d.app);
    let (p, slots) = (d.page(), slots(&d.app));
    eq(slots[0], Rect::new(MARGIN, MARGIN, 1184, 152))?;
    // The clock has no outline: its ink is its own, inside the slot and short of its edges.
    let ink = ink_inside(&p, slots[0])?;
    eq(ink.w < slots[0].w - 100, true)?;
    eq(d.ink(&p, d.names()).is_some(), true)?;
    for s in &slots[1..] {
        eq(ink_inside(&p, *s)?, whole(*s))?;
    }
    Ok(())
}

/// What the dashboard sends when the clock goes from minute `from` to `to`, the digits cut:
/// each update's area, grown by two bleeds, clears the other slots.
fn sent(from: i64, to: i64) -> Result<Vec<(Rect, Waveform)>, String> {
    let mut p = pipeline(View::Dashboard);
    let mut widest = Widest::new(p.next().measure_clock_digits());
    let home = sample_state();
    say(p.next(), &seen(&home, from), &mut widest);
    let cut = ui::cuts(p.next());
    let zones = Zones {
        pictures: &[],
        cut: &cut,
    };
    p.first(&zones);
    let updates = p.advance(|app| say(app, &seen(&home, to), &mut widest), &zones);
    eq(updates.is_empty(), false)?;
    let slots = slots(p.next());
    let bleed = 2 * ui::INK_BLEED;
    for u in &updates {
        let grown = Rect::new(
            u.area.x.saturating_sub(bleed),
            u.area.y.saturating_sub(bleed),
            u.area.w + 2 * bleed,
            u.area.h + 2 * bleed,
        );
        for other in &slots[1..] {
            if grown.intersects(other) {
                return Err(format!("{:?} reaches {other:?}", u.area));
            }
        }
    }
    Ok(updates.into_iter().map(|u| (u.area, u.waveform)).collect())
}

pub fn a_new_day_redraws_only_the_clock() -> Result<(), String> {
    // The same time on the next day: only the names change, and they are grey.
    let sent = sent(9 * 60 + 41, 33 * 60 + 41)?;
    let mut d = desk();
    d.at(9 * 60 + 41);
    let (slot, names) = (d.slot(), d.names());
    let region = Rect::new(names.x - 4, slot.y, names.w + 4, slot.h);
    for (area, waveform) in &sent {
        eq(waveform, &Waveform::Gc16)?;
        eq(region.holds(*area), true)?;
    }
    Ok(())
}

pub fn the_clock_s_boxes_stay_clear_of_the_other_slots() -> Result<(), String> {
    // Midnight changes the time and both names; 9:41 to 9:42 only the time.
    sent(23 * 60 + 59, 24 * 60)?;
    sent(9 * 60 + 41, 9 * 60 + 42)?;
    sent(9 * 60 + 59, 10 * 60).map(|_| ())
}

/// A pipeline on the dashboard with the app's cuts, saying the sample home's minutes.
struct Ticker {
    p: render::Pipeline<ui::App>,
    widest: Widest,
    home: DashState<'static>,
}

impl Ticker {
    /// Shows `home` at `minute`; the first page is drawn.
    fn new(home: DashState<'static>, minute: i64) -> Self {
        let p = pipeline(View::Dashboard);
        let mut widest = Widest::new(p.next().measure_clock_digits());
        say(p.next(), &seen(&home, minute), &mut widest);
        let mut t = Ticker { p, widest, home };
        let cut = ui::cuts(t.p.next());
        t.p.first(&Zones {
            pictures: &[],
            cut: &cut,
        });
        t
    }

    /// Says `minute`; what it sends.
    fn to(&mut self, minute: i64) -> Vec<(Rect, Waveform)> {
        let Ticker { p, widest, home } = self;
        // The runner asks for the cuts after the change, as here.
        say(p.next(), &seen(home, minute), widest);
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
        let area = sent.first().map(|s| s.0);
        eq(
            (
                sent.len(),
                sent.first().map(|s| s.1),
                area.map(|a| digits.holds(a)),
            ),
            (1, Some(Waveform::Du), Some(true)),
        )
        .map_err(|e| format!("minute {minute}: {e}"))?;
    }
    Ok(())
}

/// The time's width changes, and the digits stay black and white: DU over the old and new
/// boxes, unless the digit count changes.
pub fn a_minute_that_changes_the_width_is_still_du() -> Result<(), String> {
    // 1:59 to 2:00: the 1 is narrower than the 2, so every digit moves.
    let mut t = Ticker::new(sample_state(), H + 59);
    let digits = t.digits();
    let sent = t.to(2 * H);
    eq(sent.len(), 1)?;
    eq(sent[0].1, Waveform::Du)?;
    eq(digits.holds(sent[0].0), true)?;
    // The same in 24-hour; 9:59 to 10:00 adds a digit and the names move: GC16.
    let mut t = Ticker::new(twenty_four(), 11 * H + 59);
    eq(
        t.to(12 * H).iter().map(|s| s.1).collect::<Vec<_>>(),
        vec![Waveform::Du],
    )?;
    let mut t = Ticker::new(twenty_four(), 9 * H + 59);
    let sent = t.to(10 * H);
    eq(
        sent.iter().map(|s| s.1).collect::<Vec<_>>(),
        vec![Waveform::Gc16],
    )
}

/// The digits' cut keeps them black and white, so they are DU, and the names, grey, are
/// GC16. They are 32 px apart, so their updates merge only if the bleed is 16 px or more.
pub fn midnight_is_du_over_the_digits_and_gc16_over_the_names() -> Result<(), String> {
    let mut t = Ticker::new(sample_state(), 23 * H + 59);
    let (cut, slot) = (t.digits(), slots(t.p.next())[0]);
    let sent = t.to(24 * H);
    eq(
        sent.iter().map(|s| s.1).collect::<Vec<_>>(),
        vec![Waveform::Du, Waveform::Gc16],
    )?;
    let (digits, names) = (sent[0].0, sent[1].0);
    eq(
        (cut.holds(digits), slot.holds(names), names.x >= cut.right()),
        (true, true, true),
    )
}

/// 23:59 to 0:00 in 24-hour with no leading zero drops a digit: the digits move and the names
/// move with them, one GC16 over both.
pub fn midnight_without_a_leading_zero_is_gc16_over_the_digits() -> Result<(), String> {
    let mut t = Ticker::new(twenty_four(), 23 * H + 59);
    let (cut, slot) = (t.digits(), slots(t.p.next())[0]);
    let sent = t.to(24 * H);
    eq(
        sent.iter().map(|s| s.1).collect::<Vec<_>>(),
        vec![Waveform::Gc16],
    )?;
    eq(
        (slot.holds(sent[0].0), sent[0].0.x <= cut.x + cut.w / 2),
        (true, true),
    )
}

pub fn ten_o_clock_is_one_gc16_update_and_leaves_no_grey_in_the_cut() -> Result<(), String> {
    let mut t = Ticker::new(sample_state(), 9 * H + 59);
    let sent = t.to(10 * H);
    eq(
        sent.iter().map(|s| s.1).collect::<Vec<_>>(),
        vec![Waveform::Gc16],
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

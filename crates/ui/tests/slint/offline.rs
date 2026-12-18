use golden::{Image, eq, golden};
use protocol::DashState;
use render::{Pipeline, Rect, Waveform, Zones};
use slint::ComponentHandle;
use ui::View;
use ui::dashboard::{Seen, sample_state};

use crate::clock::seen;
use crate::dashboard::slots;
use crate::looks::pipeline;
use crate::{Kept, say};

/// The dashboard on a pipeline with the app's cuts, saying the sample home's minutes, or nothing
/// when the device has no clock.
struct Panel {
    p: Pipeline<ui::App>,
    kept: Kept,
    home: DashState<'static>,
}

/// What the device has seen: the minute of the sample home, or no state, and the mark.
#[derive(Clone, Copy)]
struct Look {
    minute: Option<i64>,
    offline: bool,
    updating: bool,
}

const CLOCK: Look = Look {
    minute: Some(9 * 60 + 41),
    offline: false,
    updating: false,
};
const NO_CLOCK: Look = Look {
    minute: None,
    offline: false,
    updating: false,
};

impl Look {
    fn offline(self) -> Look {
        Look {
            offline: true,
            ..self
        }
    }

    fn updating(self) -> Look {
        Look {
            updating: true,
            ..self
        }
    }

    fn at(self, minute: i64) -> Look {
        Look {
            minute: Some(minute),
            ..self
        }
    }
}

impl Panel {
    fn say(&mut self, look: Look) {
        say_look(self.p.next(), &self.home, look, &mut self.kept);
    }

    /// Shows `look` and draws the first page.
    fn new(look: Look) -> Panel {
        let p = pipeline(View::Dashboard);
        let kept = Kept::new(p.next());
        let mut panel = Panel {
            p,
            kept,
            home: sample_state(),
        };
        panel.say(look);
        let cut = ui::cuts(panel.p.next());
        panel.p.first(&Zones {
            pictures: &[],
            cut: &cut,
        });
        panel
    }

    /// Says `look`; what the panel is sent.
    fn to(&mut self, look: Look) -> Vec<(Rect, Waveform)> {
        self.say(look);
        let cut = ui::cuts(self.p.next());
        let zones = Zones {
            pictures: &[],
            cut: &cut,
        };
        let sent = self.p.advance(|_| {}, &zones);
        sent.into_iter().map(|u| (u.area, u.waveform)).collect()
    }
}

/// The slot's right-hand part under the weekday and date, where the mark goes with a clock.
fn under_the_date(panel: &Panel) -> Rect {
    let (slot, g) = (
        slots(panel.p.next())[0],
        panel.p.next().global::<ui::ClockText>(),
    );
    let end = (g.get_hours_width() + g.get_rest_width()).ceil() as u16;
    let x = slot.x + end + 32;
    Rect::new(x, slot.y + 120, slot.right() - x, 80)
}

/// The bottom margin, which a tray at the screen's middle is the only occupant of.
const MARGIN_STRIP: Rect = Rect::new(0, 1372, 1872, 32);
/// The tray's 24-px icon in the middle of the margin.
const TRAY_ICON: Rect = Rect::new(924, 1376, 24, 24);

pub fn the_mark_under_the_date_comes_and_goes_as_one_small_update() -> Result<(), String> {
    let mut panel = Panel::new(CLOCK);
    let place = under_the_date(&panel);
    let on = panel.to(CLOCK.offline());
    // Words in grey, so GC16; the box is the mark's and nothing else.
    eq(on.len(), 1)?;
    eq(on[0].1, Waveform::Gc16)?;
    eq(place.holds(on[0].0), true)?;
    // The mark is 32 px of icon, a gap and the word: a small box.
    eq(on[0].0.w < 160 && on[0].0.h < 40, true)?;
    // Clearing is one update over the same box, to paper: black and white, so DU.
    let off = panel.to(CLOCK);
    eq(off.len(), 1)?;
    eq(off[0].0, on[0].0)?;
    eq(off[0].1, Waveform::Du)
}

/// Whatever the minute does, the mark's box stays apart from the digits' by more than two ink
/// bleeds, so the runner sends two updates and never one over both. The gap is the clock's 32 px
/// between its block, as wide as the widest digits, and the names.
pub fn a_minute_and_the_mark_are_two_updates() -> Result<(), String> {
    let bleed = 2 * ui::INK_BLEED;
    for (from, to) in [
        (9 * 60 + 41, 9 * 60 + 42),
        (9 * 60 + 59, 10 * 60),
        (12 * 60 + 59, 13 * 60),
        (8 * 60 + 8, 8 * 60 + 9),
        (20 * 60 + 8, 20 * 60 + 9),
    ] {
        let mut panel = Panel::new(CLOCK.at(from));
        let place = under_the_date(&panel);
        let sent = panel.to(CLOCK.offline().at(to));
        eq(sent.len(), 2)?;
        let (digits, mark) = (sent[0], sent[1]);
        eq((digits.1, mark.1), (Waveform::Du, Waveform::Gc16))?;
        eq(place.holds(mark.0), true)?;
        if digits.0.right() + bleed > mark.0.x {
            return Err(format!(
                "{from} to {to}: {:?} is within a bleed of {:?}",
                digits.0, mark.0
            ));
        }
        // With the mark up, a minute is the one update over the digits.
        let tick = panel.to(CLOCK.offline().at(to + 1));
        eq(tick.len(), 1)?;
        eq(tick[0].1, Waveform::Du)?;
        // And so is clearing it with a minute.
        let clear = panel.to(CLOCK.at(to + 2));
        eq(clear.len(), 2)?;
        eq(clear.iter().all(|u| u.1 == Waveform::Du), true)?;
    }
    Ok(())
}

/// The mark starts 32 px past the time's block, which is as wide as the widest digits, and 32 is
/// more than two ink bleeds: the seam the test above relies on.
pub fn the_mark_keeps_a_gap_wider_than_two_ink_bleeds_from_the_time() -> Result<(), String> {
    let panel = Panel::new(CLOCK.offline());
    let space = panel.p.next().global::<ui::Space>().get_l();
    eq(space, 32.0)?;
    eq(space > f32::from(2 * ui::INK_BLEED), true)?;
    let g = panel.p.next().global::<ui::ClockText>();
    let block_end = (g.get_hours_width() + g.get_rest_width()).ceil() as u16;
    eq(
        under_the_date(&panel).x,
        slots(panel.p.next())[0].x + block_end + 32,
    )
}

pub fn without_a_clock_the_mark_is_an_icon_in_the_margin_s_tray() -> Result<(), String> {
    let mut panel = Panel::new(NO_CLOCK);
    let on = panel.to(NO_CLOCK.offline());
    eq(on.len(), 1)?;
    eq(on[0].1, Waveform::Gc16)?;
    // Centred on the screen, which is the gutter between Bottom 2 and Bottom 3, and inside
    // the bottom margin.
    let area = on[0].0;
    eq(MARGIN_STRIP.holds(area), true)?;
    eq(area.x + area.w / 2, 936)?;
    eq(area.w <= 40 && area.h <= 32, true)?;
    let off = panel.to(NO_CLOCK);
    eq(off.len(), 1)?;
    eq(off[0].0, area)
}

pub fn the_mark_is_in_one_place_at_a_time() -> Result<(), String> {
    let ink = |look: Look, r: Rect| {
        let (surface, app) = crate::show(View::Dashboard);
        let mut kept = Kept::new(&app);
        say_look(&app, &sample_state(), look, &mut kept);
        crate::page(&surface).crop(r).ink()
    };
    let panel = Panel::new(CLOCK);
    let under = under_the_date(&panel);
    // With a clock, under the date and not in the tray; without one, the other way round.
    eq(ink(CLOCK.offline(), under).is_some(), true)?;
    eq(ink(CLOCK.offline(), MARGIN_STRIP), None)?;
    eq(ink(NO_CLOCK.offline(), under), None)?;
    eq(ink(NO_CLOCK.offline(), TRAY_ICON).is_some(), true)
}

/// With the weather alone in the layout and the device offline, the mark is in the tray: no
/// clock is drawn to carry it. With the clock in Top 1 it is under the date, as before.
pub fn the_mark_is_in_the_tray_when_the_layout_draws_no_clock() -> Result<(), String> {
    use protocol::{Slot, overview::TOP_2};
    let sample = sample_state();
    let weather = sample.slots.iter().nth(1).expect("the sample has weather");
    let mut alone = sample_state();
    alone.slots = vec![Slot {
        id: TOP_2,
        widget: weather.widget,
    }]
    .into();
    let ink = |home: &DashState<'_>, r: Rect| {
        let (surface, app) = crate::show(View::Dashboard);
        let mut kept = Kept::new(&app);
        say_look(&app, home, CLOCK.offline(), &mut kept);
        crate::page(&surface).crop(r).ink()
    };
    eq(ink(&alone, TRAY_ICON).is_some(), true)?;
    eq(ink(&sample, TRAY_ICON), None)?;
    eq(
        ink(&sample, under_the_date(&Panel::new(CLOCK))).is_some(),
        true,
    )
}

/// The tray is always there and normally empty, with a clock or without.
pub fn the_tray_is_empty_unless_something_is_wrong() -> Result<(), String> {
    for look in [CLOCK, NO_CLOCK] {
        let (surface, app) = crate::show(View::Dashboard);
        let mut kept = Kept::new(&app);
        say_look(&app, &sample_state(), look, &mut kept);
        eq(crate::page(&surface).crop(MARGIN_STRIP).ink(), None)?;
    }
    Ok(())
}

fn say_look(app: &ui::App, home: &DashState<'_>, look: Look, kept: &mut Kept) {
    let seen = match look.minute {
        Some(minute) => Seen {
            offline: look.offline,
            updating: look.updating,
            ..seen(home, minute)
        },
        None => Seen {
            offline: look.offline,
            updating: look.updating,
            ..Seen::default()
        },
    };
    say(app, &seen, kept);
}

fn golden_of(look: Look, name: &str) -> Result<(), String> {
    let (surface, app) = crate::show(View::Dashboard);
    let mut kept = Kept::new(&app);
    say_look(&app, &sample_state(), look, &mut kept);
    // As the panel draws it, the digits black and white.
    let cut = ui::cuts(&app);
    let zones = Zones {
        pictures: &[],
        cut: &cut,
    };
    golden!(golden::Image::of(&surface.render(&zones)), name)
}

/// The dashboard with a clock, and the mark under its date.
pub fn dashboard_offline_golden() -> Result<(), String> {
    golden_of(CLOCK.offline(), "dashboard-offline")
}

/// The tray's two 24-px icons side by side, centred on the screen: the offline mark, then the
/// update's.
const TRAY_PAIR: Rect = Rect::new(904, 1376, 64, 24);

/// The update icon is the tray's, with a clock or without, and comes and goes as one small
/// update. Beside the offline mark, it is the tray's second icon.
pub fn the_update_icon_is_in_the_tray_as_one_small_update() -> Result<(), String> {
    for look in [CLOCK, NO_CLOCK] {
        let mut panel = Panel::new(look);
        let on = panel.to(look.updating());
        eq(on.len(), 1)?;
        eq(on[0].1, Waveform::Gc16)?;
        eq(MARGIN_STRIP.holds(on[0].0), true)?;
        eq(on[0].0.w <= 40 && on[0].0.h <= 32, true)?;
        // Alone, the icon is centred on the screen like the offline mark.
        eq(on[0].0.x + on[0].0.w / 2, 936)?;
        let off = panel.to(look);
        eq(off.len(), 1)?;
        eq(off[0].0, on[0].0)?;
    }
    // Without a clock the offline mark is already in the tray, and the icon joins it.
    let mut panel = Panel::new(NO_CLOCK.offline());
    let both = panel.to(NO_CLOCK.offline().updating());
    eq(both.len(), 1)?;
    eq(TRAY_PAIR.holds(both[0].0), true)?;
    eq(both[0].0.w > 24, true)?;
    // Updating ends while offline stays: the tray shrinks back to the cloud alone, centred.
    let back = panel.to(NO_CLOCK.offline());
    eq(back.len(), 1)?;
    eq(TRAY_PAIR.holds(back[0].0), true)?;
    // What the panel itself shows, so a download icon left over would be ink beside the cloud.
    let tray = Image::of(panel.p.shown())
        .crop(TRAY_PAIR)
        .ink()
        .ok_or("nothing is drawn")?;
    let icon = Rect::new(TRAY_PAIR.x + tray.x, TRAY_PAIR.y + tray.y, tray.w, tray.h);
    eq(TRAY_ICON.holds(icon), true)?;
    eq(icon.x + icon.w / 2, 936)
}

/// The update boot draws the update icon alone, with no dashboard: its box is the tray's icon
/// on the dashboard, level for level, and paper around it.
pub fn the_update_boot_draws_the_tray_s_icon() -> Result<(), String> {
    let mark = ui::icons::update_mark();
    let (surface, app) = crate::show(View::Dashboard);
    let mut kept = Kept::new(&app);
    say_look(&app, &sample_state(), NO_CLOCK.updating(), &mut kept);
    let frame = surface.render(&Zones::default());
    let packed = render::E1003.pack(mark.area.w, &mark.levels);
    eq(frame.area(mark.area) == packed, true)?;
    // The box is the margin's, so the dashboard draws nothing else in it.
    eq(MARGIN_STRIP.holds(mark.area), true)
}

/// The dashboard with no clock, and the offline mark and the update icon in the tray.
pub fn dashboard_offline_updating_golden() -> Result<(), String> {
    golden_of(NO_CLOCK.offline().updating(), "dashboard-offline-updating")
}

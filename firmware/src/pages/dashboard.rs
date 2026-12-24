//! The production build's pages: the dashboard, which `Live` fills from the add-on and the
//! clock. `pages/gallery.rs` has the same interface.
//!
//! The loop wakes for a touch, a post from the link thread (`io::Handle`), a bare wake from it
//! (the clock was set) and the dashboard's next change by itself (`Live::wait`): the earliest
//! of the minute's end, if a clock is drawn, and the times its calendars and weather give.
//!
//! While the battery is low and unplugged (`Io::low_battery`) the empty-battery screen replaces
//! the dashboard and holds still: `Live` takes the add-on's posts but draws nothing and waits for
//! nothing of the clock, until the battery is no longer low and the dashboard is drawn again.
//!
//! A tap on a calendar widget opens its page over the dashboard. While it is open the loop wakes
//! for the earlier of the page's next change by itself and its idle close, and the dashboard
//! draws nothing; closing draws the dashboard again, whole.

use std::time::{Duration, Instant};

use protocol::{Date, UtcMillis, UtcSeconds};
use render::{Cleanup, Event, Runner};
use ui::View;
use ui::battery_empty::{self, Hold, Turn};
use ui::calendar_widget::Shown as Calendars;
use ui::clock::Widest;
use ui::dashboard::{self, ClockText, Seen};
use ui::pages::{Draw, Over};
use ui::slots::Layout;
use ui::weather_widget::Shown;

use crate::clock;
use crate::device::Device;
use crate::fonts;
use crate::io::Io;
use crate::live::Update;
use crate::ota;
use crate::sleep;

/// The only page.
#[derive(Clone, Copy, PartialEq)]
pub struct Page;

impl Page {
    pub fn first() -> Page {
        Page
    }

    pub fn name(self) -> &'static str {
        "dashboard"
    }

    /// There is no other page to turn to.
    pub fn turn(&mut self, _: Event) -> bool {
        false
    }

    /// The app already shows the dashboard; `Live` says what is on it.
    pub fn apply(self, _: &ui::App) {}
}

/// Runs when the app is made.
pub fn started(_: &ui::App) {}

/// Runs for each event the runner hands over, before the page turns for it.
pub fn event(_: Page, _: Event) {}

/// Runs after the page turned and was drawn.
pub fn turned(_: Page) {}

/// The UI thread's side: the update it shows, and what is on the panel of it.
pub struct Live {
    held: Update,
    /// Whether `held` has a state; the time draws nothing without one.
    stated: bool,
    /// The buffer a take swaps the mailbox's with.
    spare: Update,
    widest: Widest,
    /// The weather widget's texts, the ones on the panel.
    weather: Shown,
    /// The calendar widgets' lines, the ones on the panel.
    calendars: Calendars,
    /// The clock's text, as it is on the panel.
    drawn: ClockText,
    /// What each slot draws, as it is on the panel.
    layout: Layout,
    /// Whether the mark that the add-on is out of reach is on the panel.
    offline: bool,
    /// Whether the update icon is on the panel.
    updating: bool,
    /// What the battery mark on the panel shows.
    battery: Option<battery::Mark>,
    /// Whether the empty-battery screen shows.
    hold: Hold,
    /// When the dashboard next changes by itself, as of the last look (`next_change`). None
    /// before a state and a clock reading, and when no widget changes with time alone.
    due: Option<UtcSeconds>,
    /// The instant of the last look, by the clock.
    looked: Option<UtcSeconds>,
    /// The local day of the last cleanup, or of the first look.
    cleaned: Option<Date>,
    /// The page open over the dashboard, by the monotonic clock of `started`.
    over: Over,
    started: Instant,
}

impl Live {
    pub fn new(runner: &mut Runner<ui::App, Device>) -> Live {
        let widest = Widest::new(runner.next().measure_clock_digits());
        let weather = Shown::new();
        let calendars = Calendars::new(runner.next(), fonts::strings());
        let over = Over::new(runner.next());
        Live {
            held: Update::new(),
            stated: false,
            spare: Update::new(),
            widest,
            weather,
            calendars,
            drawn: ClockText::default(),
            layout: Layout::FRESH,
            offline: false,
            updating: false,
            battery: None,
            hold: Hold::new(),
            due: None,
            looked: None,
            cleaned: None,
            over,
            started: Instant::now(),
        }
    }

    /// A touch: the open page, if any, is not idle.
    pub fn touched(&mut self) {
        self.over.touched(self.started.elapsed());
    }

    /// Draws what a post or the time has changed since the last call. The clock is read once,
    /// at the top, and the cycle draws from that reading: the link thread may set the clock at
    /// any time. The time changes something only when it reaches `due`, or when the clock is set
    /// far back from the last look.
    pub fn poll(&mut self, runner: &mut Runner<ui::App, Device>, io: &Io) {
        let now = clock::now();
        let posted = io.take_update(&mut self.spare);
        if posted {
            std::mem::swap(&mut self.held, &mut self.spare);
            self.stated = self.held.state().is_some();
        }
        // Read after the take: a post that ends the mark has cleared it already.
        let offline = io.offline();
        let updating = io.updating();
        let battery = io.mark();
        let state = self.held.state();
        let seen = Seen {
            state: state.as_ref(),
            now,
            offline,
            updating,
            battery,
        };
        // The empty-battery screen replaces an open page too, and the dashboard comes back.
        let turn = self.hold.look(
            io.low_battery(),
            View::Dashboard,
            &seen,
            fonts::strings(),
            Instant::now(),
        );
        let mut restoring = match turn {
            Turn::Enter => {
                log::info!("battery empty: screen on");
                self.over.close();
                runner.controller().refresh_temperature();
                let since = self.hold.since();
                runner.redraw(|app| battery_empty::show(app, fonts::strings(), since));
                return;
            }
            Turn::Since => {
                log::debug!("battery empty: time known");
                let since = self.hold.since().unwrap_or_default();
                runner.change(|app| battery_empty::show_since(app, since));
                return;
            }
            Turn::Leave { back } => {
                log::info!("battery empty: screen off");
                Some(back)
            }
            Turn::Restart => sleep::leave(),
            Turn::Same if self.hold.showing() => {
                // A pending app keeps the radio and controller on until confirmed: without
                // contact the watcher rolls it back.
                let confirmed = !ota::awaits_confirmation();
                if self.hold.settled(confirmed && runner.settled()) {
                    sleep::enter(runner);
                }
                return;
            }
            Turn::Same => None,
        };
        let draw = self.over.step(
            state.as_ref(),
            now.map(UtcMillis::seconds),
            self.started.elapsed(),
            fonts::strings(),
            posted,
        );
        match draw {
            Draw::Dashboard => {}
            Draw::Closed => {
                log::debug!("page: closed");
                restoring = Some(View::Dashboard);
            }
            Draw::Same => return,
            Draw::Opened | Draw::Changed => {
                let over = &mut self.over;
                let t = Instant::now();
                runner.controller().refresh_temperature();
                if draw == Draw::Opened {
                    redraw(runner, |app| over.show(app));
                } else {
                    runner.change(|app| over.show(app));
                }
                log::debug!("page: render {} ms", t.elapsed().as_millis());
                return;
            }
        }
        let marked =
            offline != self.offline || updating != self.updating || battery != self.battery;
        let timed = self.stated
            && dashboard::needs_draw(self.due, self.looked, now.map(UtcMillis::seconds));
        if !posted && !timed && !marked && restoring.is_none() {
            return;
        }
        let layout = Layout::of(state.as_ref());
        let text = dashboard::clock_text_on(&seen, &layout, &mut self.widest);
        // What the time alone changes is what the widgets on the layout say of themselves: the
        // clock's digits and labels on the minute, the weather's days at a local midnight or a
        // change of offset, its reading at the minute its times are rounded to, and a
        // calendar's lines at local hour boundaries, at midnight and when it goes stale. With
        // no state the time changes nothing, and the loop waits for a wake.
        self.due = dashboard::next_change(&seen, &layout, &self.calendars);
        self.looked = now.map(UtcMillis::seconds);
        // `show` gives the app what this keeps.
        let weather = self.weather.update(dashboard::weather_view(&seen).as_ref());
        let relaid = layout != self.layout;
        let calendar = self
            .calendars
            .update(&seen, &layout, &|text| runner.next().body_width(text));
        if text == self.drawn && !marked && !weather && !relaid && !calendar && restoring.is_none()
        {
            if posted {
                log::debug!("state: unchanged");
            }
            return;
        }
        let changed = text != self.drawn;
        // A new local day, by the clock alone: the labels come and go with the add-on.
        let today = dashboard::local_date(&seen);
        // A whole-screen draw after the empty screen cleans what a cleanup would.
        let midnight =
            restoring.is_none() && today.is_some_and(|d| dashboard::cleanup_due(d, self.cleaned));
        self.cleaned = self.cleaned.max(today);
        self.drawn = text;
        if layout.refused != self.layout.refused {
            for (slot, kind) in layout.refused.iter().enumerate() {
                if let Some(kind) = kind {
                    log::warn!("slot {slot} cannot draw a {kind:?} widget: left empty");
                }
            }
        }
        if let Some(id) = layout
            .unknown
            .filter(|_| layout.unknown != self.layout.unknown)
        {
            log::warn!("layout {} is not known: every slot left empty", id.0);
        }
        self.layout = layout;
        if offline != self.offline {
            log::info!("offline mark {}", if offline { "on" } else { "off" });
        }
        if updating != self.updating {
            log::info!("update icon {}", if updating { "on" } else { "off" });
        }
        if battery != self.battery {
            log::info!("battery mark {battery:?}");
        }
        self.offline = offline;
        self.updating = updating;
        self.battery = battery;
        let device = runner.controller();
        device.refresh_temperature();
        let (widest, shown, calendars) = (&mut self.widest, &mut self.weather, &mut self.calendars);
        let t = Instant::now();
        let draw = |app: &ui::App| {
            if let Some(back) = restoring {
                app.set_view(back);
            }
            dashboard::show(app, &seen, widest, shown, calendars);
        };
        match restoring {
            Some(_) => redraw(runner, draw),
            None => runner.change(draw),
        }
        let ms = t.elapsed().as_millis();
        // One render serves every cause, and each says so: a state that clears the mark and a
        // tick that coincides with it show up as separate lines.
        if restoring.is_some() {
            log::debug!("dashboard: render {ms} ms, whole");
        } else if posted {
            log::debug!("state update: render {ms} ms");
        } else if changed {
            log::debug!("time {}: render {ms} ms", self.drawn.time);
        } else if weather {
            log::debug!("weather: render {ms} ms");
        } else if calendar {
            log::debug!("calendar: render {ms} ms");
        }
        if marked {
            log::debug!("status marks: render {ms} ms");
        }
        if midnight {
            // One pass: the digits and the names, and with them everything left in DU or black
            // and white since the last night.
            let clock = dashboard::clock_slot(runner.next());
            match runner.clean_up(&[clock]) {
                Cleanup::Areas(n) => log::debug!("midnight cleanup: {n} areas"),
                Cleanup::Whole => log::debug!("midnight cleanup: whole screen"),
            }
        }
    }

    /// Whether a page turn may be drawn. The dashboard has no other page.
    pub fn draws(&self) -> bool {
        true
    }

    /// How long the loop may wait with nothing to do: until the dashboard next changes by
    /// itself, by the clock as it is now, and while the empty-battery screen shows, until a
    /// wake. A change that is due waits no time, and with none due the wait ends only with a
    /// wake. It is never longer than `IDLE`. While a page is open, the earlier of its next
    /// change and its idle close.
    pub fn wait(&self) -> Duration {
        // The screen's refresh is waited for, so that the controller goes off once it is done.
        if self.hold.settling() {
            return SETTLE_LOOK;
        }
        if self.hold.showing() {
            return IDLE;
        }
        let now = clock::now();
        if let Some(wait) = self.over.wait(now, self.started.elapsed()) {
            return wait.min(IDLE);
        }
        match (self.due, now) {
            (Some(due), Some(now)) => dashboard::wait_until(due, now).min(IDLE),
            _ => IDLE,
        }
    }
}

/// Draws the whole screen, clearing its ghosts if the build does.
fn redraw(runner: &mut Runner<ui::App, Device>, change: impl FnOnce(&ui::App)) {
    if crate::CLEAR_GHOST {
        runner.redraw_clearing(change);
    } else {
        runner.redraw(change);
    }
}

/// How often the loop looks for the empty-battery screen's refresh to have finished.
const SETTLE_LOOK: Duration = Duration::from_millis(100);

/// A wait that ends only with a wake. An hour, for `pthread_cond_timedwait` counts the wait
/// in milliseconds of a 32-bit `long` (24 days at most) and a larger one wraps and returns at once.
const IDLE: Duration = Duration::from_secs(3600);

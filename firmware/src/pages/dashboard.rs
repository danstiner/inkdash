//! The production build's pages: the dashboard, which `Live` fills from the add-on and the
//! clock. `pages/gallery.rs` has the same interface.
//!
//! The loop wakes for a touch, a post from the link thread (`io::Waker`) and the next visible
//! change (`Live::wait`); nothing repeats.

use std::time::{Duration, Instant};

use protocol::{DashState, UtcMillis};
use render::{Cleanup, Event, Runner};
use ui::clock::Widest;
use ui::dashboard::{self, ClockText, Seen};
use ui::weather_widget::Shown;

use crate::clock;
use crate::device::Device;
use crate::io::Io;
use crate::live::Update;

/// A wait that ends only with a wake. An hour, for `pthread_cond_timedwait` counts the wait
/// in milliseconds of a 32-bit `long` (24 days at most) and a larger one wraps and returns at once.
const IDLE: Duration = Duration::from_secs(3600);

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
    /// The buffer a take swaps the mailbox's with.
    spare: Update,
    widest: Widest,
    /// The weather widget's texts, the ones on the panel.
    weather: Shown,
    drawn: ClockText,
    /// Whether the mark that the add-on is out of reach is on the panel.
    offline: bool,
    /// Whether the update icon is on the panel.
    updating: bool,
    /// When the clock next changes, as of the last look.
    due: Option<UtcMillis>,
    /// The local day of the last cleanup, or of the first look.
    cleaned: Option<i64>,
}

impl Live {
    pub fn new(runner: &mut Runner<ui::App, Device>) -> Live {
        let widest = Widest::new(runner.next().measure_clock_digits());
        let weather = Shown::of(runner.next());
        Live {
            held: Update::new(),
            spare: Update::new(),
            widest,
            weather,
            drawn: ClockText::default(),
            offline: false,
            updating: false,
            due: None,
            cleaned: None,
        }
    }

    /// How long the loop may wait with nothing to do: until the next visible change.
    pub fn wait(&self) -> Duration {
        let state = self.held.state();
        let now = clock::now();
        let seen = seen(
            &self.held,
            state.as_ref(),
            now,
            (self.offline, self.updating),
        );
        dashboard::change_in(&seen).map_or(IDLE, clock::real)
    }

    /// Draws what a post or the time has changed since the last call. The clock is stepped
    /// first, so the cycle reads one time and the clock does not move under it.
    pub fn poll(&mut self, runner: &mut Runner<ui::App, Device>, io: &Io) {
        let reading = clock::wake();
        let now = reading.now;
        let posted = io.take_update(&mut self.spare);
        if posted {
            std::mem::swap(&mut self.held, &mut self.spare);
        }
        let ticked = matches!((self.due, now), (Some(due), Some(now)) if now >= due);
        // Read after the take: a post that ends the mark has cleared it already.
        let offline = io.offline();
        let updating = io.updating();
        let marked = offline != self.offline || updating != self.updating;
        if !posted && !ticked && !marked && !reading.stepped {
            return;
        }
        let state = self.held.state();
        let seen = seen(&self.held, state.as_ref(), now, (offline, updating));
        let text = dashboard::clock_text(&seen, &mut self.widest);
        self.due = dashboard::changes_at(&seen);
        // `show` gives the app what this keeps.
        let weather = self.weather.update(dashboard::weather_view(&seen).as_ref());
        if text == self.drawn && !marked && !weather {
            if reading.stepped {
                log::debug!("clock stepped: unchanged");
            }
            if posted {
                log::debug!("state: unchanged");
            }
            return;
        }
        let changed = text != self.drawn;
        // A new local day, by the clock alone: the labels come and go with the add-on.
        let today = dashboard::local_date(&seen);
        let midnight = today.is_some_and(|d| dashboard::cleanup_due(d, self.cleaned));
        self.cleaned = self.cleaned.max(today);
        self.drawn = text;
        if offline != self.offline {
            log::info!("offline mark {}", if offline { "on" } else { "off" });
        }
        if updating != self.updating {
            log::info!("update icon {}", if updating { "on" } else { "off" });
        }
        self.offline = offline;
        self.updating = updating;
        let device = runner.controller();
        device.refresh_temperature();
        let (widest, shown) = (&mut self.widest, &mut self.weather);
        let t = Instant::now();
        runner.change(|app| dashboard::show(app, &seen, widest, shown));
        let ms = t.elapsed().as_millis();
        // One render serves every cause, and each says so: a state that clears the mark and a
        // tick that coincides with it show up as separate lines.
        if posted {
            log::debug!("state update: render {ms} ms");
        } else if changed {
            log::debug!("time {}: render {ms} ms", self.drawn.time);
        } else if weather {
            log::debug!("weather: render {ms} ms");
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
}

/// What the device has seen: the update, and the wall clock.
fn seen<'a>(
    held: &'a Update,
    state: Option<&'a DashState<'a>>,
    now: Option<UtcMillis>,
    (offline, updating): (bool, bool),
) -> Seen<'a> {
    Seen {
        state,
        heard: held.heard,
        last_heard: held.last_heard,
        now,
        offline,
        updating,
    }
}

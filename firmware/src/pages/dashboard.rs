//! The production build's pages: the dashboard, which `Live` fills from the add-on and the
//! clock. `pages/gallery.rs` has the same interface.
//!
//! The loop wakes for a touch, a post from the link thread (`io::Waker`) and the next visible
//! change (`Live::wait`); nothing repeats.

use std::time::Duration;

use protocol::{DashState, UtcMillis};
use render::{Cleanup, Event, Runner};
use ui::clock::Widest;
use ui::dashboard::{self, ClockText, Seen};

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

/// A change drawn and not yet shown: what to log when the panel has settled.
struct Pending {
    kind: &'static str,
    time: String,
}

/// The UI thread's side: the update it shows, and what is on the panel of it.
pub struct Live {
    held: Update,
    /// The buffer a take swaps the mailbox's with.
    spare: Update,
    widest: Widest,
    drawn: ClockText,
    /// When the clock next changes, as of the last look.
    due: Option<UtcMillis>,
    /// The local day of the last cleanup, or of the first look.
    cleaned: Option<i64>,
    pending: Option<Pending>,
}

impl Live {
    pub fn new(runner: &mut Runner<ui::App, Device>) -> Live {
        let widest = Widest::new(runner.next().measure_clock_digits());
        Live {
            held: Update::new(),
            spare: Update::new(),
            widest,
            drawn: ClockText::default(),
            due: None,
            cleaned: None,
            pending: None,
        }
    }

    /// How long the loop may wait with nothing to do: until the next visible change.
    pub fn wait(&self) -> Duration {
        let state = self.held.state();
        let seen = seen(&self.held, state.as_ref());
        dashboard::change_in(&seen).map_or(IDLE, clock::real)
    }

    /// Draws what a post or the time has changed since the last call.
    pub fn poll(&mut self, runner: &mut Runner<ui::App, Device>, io: &Io) {
        let posted = io.take_update(&mut self.spare);
        if posted {
            std::mem::swap(&mut self.held, &mut self.spare);
        }
        let ticked = matches!((self.due, clock::now()), (Some(due), Some(now)) if now >= due);
        if !posted && !ticked {
            return;
        }
        let state = self.held.state();
        let seen = seen(&self.held, state.as_ref());
        let text = dashboard::clock_text(&seen, &mut self.widest);
        self.due = dashboard::changes_at(&seen);
        if text == self.drawn {
            if posted {
                log::info!("state: unchanged");
            }
            return;
        }
        flush(&mut self.pending, runner, false);
        let kind = if posted { "state" } else { "tick" };
        let time = text.time.clone();
        // A new local day, by the clock alone: the labels come and go with the add-on.
        let today = dashboard::local_date(&seen);
        let midnight = today.is_some_and(|d| dashboard::cleanup_due(d, self.cleaned));
        self.cleaned = self.cleaned.max(today);
        self.drawn = text;
        let device = runner.controller();
        device.refresh_temperature();
        device.record(true);
        let widest = &mut self.widest;
        runner.change(|app| dashboard::show(app, &seen, widest));
        if midnight {
            // One pass: the digits and the names, and with them everything left in DU or black
            // and white since the last night.
            let clock = dashboard::clock_slot(runner.next());
            match runner.clean_up(&[clock]) {
                Cleanup::Areas(n) => log::debug!("midnight cleanup: {n} areas"),
                Cleanup::Whole => log::debug!("midnight cleanup: whole screen"),
            }
        }
        self.pending = Some(Pending { kind, time });
    }

    /// Logs the updates of the last change once the panel has settled.
    pub fn settled(&mut self, runner: &mut Runner<ui::App, Device>) {
        flush(&mut self.pending, runner, true);
    }
}

/// Logs the change's updates, as the panel showed them. `settled`: nothing more will come.
fn flush(pending: &mut Option<Pending>, runner: &mut Runner<ui::App, Device>, settled: bool) {
    let Some(Pending { kind, time }) = pending.take() else {
        return;
    };
    let device = runner.controller();
    let shows = device.shows();
    if shows.is_empty() {
        let why = if settled {
            "nothing drawn"
        } else {
            "replaced before it was shown"
        };
        log::info!("{kind} {time}: {why}");
    }
    for (waveform, area, ms) in shows {
        log::info!(
            "{kind} {time}: {waveform} {}x{} at ({}, {}), {ms} ms",
            area.w,
            area.h,
            area.x,
            area.y
        );
    }
    device.record(false);
}

/// What the device has seen: the update, and the wall clock.
fn seen<'a>(held: &'a Update, state: Option<&'a DashState<'a>>) -> Seen<'a> {
    Seen {
        state,
        heard: held.heard,
        last_heard: held.last_heard,
        now: clock::now(),
    }
}

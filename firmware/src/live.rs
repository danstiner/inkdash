//! The dashboard as the add-on's word and the clock make it: what the link thread posts, and
//! what the UI loop draws of it, when.
//!
//! The loop wakes for a touch, a post from the link thread (`io::Waker`) and the next visible
//! change (`wait`); nothing repeats.

use std::time::Duration;

use protocol::{DashState, Read, ToDevice, UtcMillis, decode};
use render::Runner;
use ui::clock::Widest;
use ui::dashboard::{self, ClockText, Heard, Seen};

use crate::clock;
use crate::device::Device;
use crate::io::Io;

/// The most bytes of one state frame, which the link keeps and the posts carry.
pub const STATE_BYTES: usize = 16 * 1024;

/// A wait that ends only with a wake: far beyond any change.
const FOREVER: Duration = Duration::from_secs(u32::MAX as u64);

/// What the link thread knows of the add-on: its last state's frame and how it stands.
pub struct Update {
    pub bytes: Vec<u8>,
    pub heard: Heard,
    pub last_heard: Option<UtcMillis>,
}

impl Update {
    /// Made once: `bytes` never grows past `STATE_BYTES`.
    pub fn new() -> Update {
        Update {
            bytes: Vec::with_capacity(STATE_BYTES),
            heard: Heard::NotSetUp,
            last_heard: None,
        }
    }

    fn state(&self) -> Option<DashState<'_>> {
        match decode::<ToDevice>(&self.bytes) {
            Ok(Read::Message(ToDevice::State(state))) => Some(state),
            _ => None,
        }
    }
}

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
    pending: Option<Pending>,
}

impl Live {
    pub fn new(widest: Widest) -> Live {
        Live {
            held: Update::new(),
            spare: Update::new(),
            widest,
            drawn: ClockText::default(),
            due: None,
            pending: None,
        }
    }

    /// How long the loop may wait with nothing to do: until the next visible change.
    pub fn wait(&self) -> Duration {
        let state = self.held.state();
        let seen = seen(&self.held, state.as_ref());
        dashboard::change_in(&seen).map_or(FOREVER, clock::real)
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
        self.drawn = text;
        let device = runner.controller();
        device.refresh_temperature();
        device.record(true);
        let widest = &mut self.widest;
        runner.change(|app| dashboard::show(app, &seen, widest));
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

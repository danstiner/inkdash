//! Which page is open over the dashboard: what opens and closes it, and what to draw of it.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use localepack::Strings;
use protocol::{DashState, UtcMillis, UtcSeconds};
use slint::ComponentHandle;

use crate::calendar_screen::{self, Shown};
use crate::{App, PageEvents, View, calendar_page, dashboard, slots};

/// How long an open page may go untouched before it closes.
pub const IDLE_CLOSE: Duration = Duration::from_secs(60 * 60);

/// What a tap asked.
#[derive(Clone, Copy)]
enum Ask {
    /// The calendar page of the widget in this slot.
    Open(usize),
    Close,
}

/// What [`Navigation::step`] asks the caller to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Draw {
    /// No page is open: the dashboard, as usual.
    Dashboard,
    /// The page closed: the dashboard, whole.
    Closed,
    /// The page opened: the page, whole ([`Navigation::show`]).
    Opened,
    /// The open page changed ([`Navigation::show`]).
    Changed,
    /// The open page is as it was: nothing.
    Same,
}

/// The calendar page over the dashboard, as one app's taps open and close it. A tap on a
/// calendar widget opens its slot's page; the page's Close, an hour without a touch, or a slot
/// that no longer holds a calendar the page may show closes it.
///
/// Whether the page is open belongs to the device alone and is never sent, so a restart shows
/// the dashboard. The idle hour is counted on the monotonic clock: a step of the wall clock can
/// neither close the page nor keep it open.
pub struct Navigation {
    /// The slot whose page is open, and when it was last touched.
    open: Option<(usize, Instant)>,
    /// What a tap asked, left by the app's callbacks for the next step.
    asked: Rc<Cell<Option<Ask>>>,
    calendar: Shown,
    /// The calendar page's room and line, from the app's tokens.
    size: (u16, u16),
    /// When the open page next changes by itself, and the instant of its last look.
    due: Option<UtcSeconds>,
    looked: Option<UtcSeconds>,
}

impl Navigation {
    /// No page open. Listens to `app`'s `PageEvents`.
    pub fn new(app: &App) -> Navigation {
        let asked = Rc::new(Cell::new(None));
        let events = app.global::<PageEvents>();
        let open = Rc::clone(&asked);
        events.on_open_calendar(move |slot| open.set(usize::try_from(slot).ok().map(Ask::Open)));
        let close = Rc::clone(&asked);
        events.on_close(move || close.set(Some(Ask::Close)));
        Navigation {
            open: None,
            asked,
            calendar: Shown::new(),
            size: calendar_screen::room_and_line(app),
            due: None,
            looked: None,
        }
    }

    /// A touch at `at`: the open page is not idle.
    pub fn touched(&mut self, at: Instant) {
        if let Some((_, touched)) = &mut self.open {
            *touched = at;
        }
    }

    /// Closes the open page and drops what a tap asked: another screen takes its place.
    pub fn close(&mut self) {
        self.open = None;
        self.asked.set(None);
    }

    /// Serves what a tap asked since the last step and says what to draw at `now` (`at` on the
    /// monotonic clock), for `state` as `pack` words it. `posted` says the state is new since
    /// the last step: an open page looks again then, and otherwise only when its own time has
    /// come.
    ///
    /// The page opens only with a clock and a calendar it may show.
    pub fn step(
        &mut self,
        state: Option<&DashState<'_>>,
        now: Option<UtcSeconds>,
        at: Instant,
        pack: Option<Strings<'_>>,
        posted: bool,
    ) -> Draw {
        let was_open = self.open.is_some();
        match self.asked.take() {
            Some(Ask::Open(slot)) if !was_open => {
                if self.look(slot, state, now, pack).is_some() {
                    self.open = Some((slot, at));
                    return Draw::Opened;
                }
            }
            Some(Ask::Close) => self.open = None,
            _ => {}
        }
        self.open = self
            .open
            .filter(|(_, touched)| at.saturating_duration_since(*touched) < IDLE_CLOSE);
        let Some((slot, _)) = self.open else {
            return if was_open {
                Draw::Closed
            } else {
                Draw::Dashboard
            };
        };
        if !posted && !dashboard::needs_draw(self.due, self.looked, now) {
            return Draw::Same;
        }
        match self.look(slot, state, now, pack) {
            Some(true) => Draw::Changed,
            Some(false) => Draw::Same,
            None => {
                self.open = None;
                Draw::Closed
            }
        }
    }

    /// Keeps what the page of `slot` shows at `now` and when it next changes. Returns whether
    /// its texts changed, or none, keeping nothing, when there is no clock or no calendar in
    /// the slot that the page may show.
    fn look(
        &mut self,
        slot: usize,
        state: Option<&DashState<'_>>,
        now: Option<UtcSeconds>,
        pack: Option<Strings<'_>>,
    ) -> Option<bool> {
        let (state, now) = state.zip(now)?;
        let calendar = slots::calendar(state, slot)?;
        let locale = state.locale.as_ref();
        let zone = &state.context.tz;
        let (room, line) = self.size;
        let page = calendar_page::view(Some(&calendar), locale, pack, zone, now, room, line)?;
        (self.due, self.looked) = (Some(page.changes_at()), Some(now));
        Some(self.calendar.update(&page, locale))
    }

    /// Makes `app` show the open page as the last step kept it.
    pub fn show(&mut self, app: &App) {
        app.set_view(View::CalendarPage);
        self.calendar.apply(app);
    }

    /// How long from `now` (`at` on the monotonic clock) until the open page next changes by
    /// itself or closes for being idle, whichever is first; none when no page is open.
    pub fn wait(&self, now: Option<UtcMillis>, at: Instant) -> Option<Duration> {
        let (_, touched) = self.open?;
        let close_in = (touched + IDLE_CLOSE).saturating_duration_since(at);
        let change_in = self
            .due
            .zip(now)
            .map(|(due, now)| dashboard::wait_until(due, now));
        Some(change_in.map_or(close_in, |change_in| change_in.min(close_in)))
    }
}

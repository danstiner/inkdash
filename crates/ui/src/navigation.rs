//! Which page is open over the dashboard: what opens and closes it, and what to draw of it.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use localepack::Strings;
use protocol::{DashState, RequestKind, UtcMillis, UtcSeconds};
use slint::ComponentHandle;

use crate::calendar_screen::{self, Shown};
use crate::cooking_pages::CookingPages;
use crate::dashboard::ClockText;
use crate::{
    App, CookbookList, PageEvents, View, calendar_page, cooking, cooking_frame, dashboard, slots,
};

/// How long an open page may go untouched before it closes.
pub const IDLE_CLOSE: Duration = Duration::from_secs(60 * 60);

/// What a tap asked.
#[derive(Clone, Copy)]
enum Ask {
    /// The calendar page of the widget in this slot.
    Calendar(usize),
    /// The Cook button: the cookbook page.
    Cook,
    /// The cookbook page's pager, forward or not.
    Turn(bool),
    Close,
}

/// The page that is open.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    /// The calendar page of the widget in this slot.
    Calendar(usize),
    /// The cooking page that the rules of [`cooking`] show.
    Cooking,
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

/// The page over the dashboard, as one app's taps open and close it. A tap on a calendar
/// widget opens its slot's page, and a tap on the Cook button the cookbook page, by the rules
/// of [`cooking`]. The page's Close, an hour without a touch, or a slot that no longer holds a
/// calendar the page may show closes it.
///
/// Whether the page is open belongs to the device alone and is never sent, so a restart shows
/// the dashboard. The idle hour is counted on the monotonic clock: a step of the wall clock can
/// neither close the page nor keep it open.
pub struct Navigation {
    /// The page that is open, and when it was last touched.
    open: Option<(Open, Instant)>,
    /// What a tap asked, left by the app's callbacks for the next step.
    asked: Rc<Cell<Option<Ask>>>,
    calendar: Shown,
    /// The calendar page's room and line, from the app's tokens.
    size: (u16, u16),
    cooking: CookingPages,
    /// The cooking page's place as of the last step.
    placed: (cooking::View, usize),
    /// When the open page next changes by itself, and the instant of its last look.
    due: Option<UtcSeconds>,
    looked: Option<UtcSeconds>,
}

impl Navigation {
    /// No page open. Listens to `app`'s `PageEvents` and its cookbook page.
    /// `response_data_bytes` is the most bytes a cookbook's frame has.
    pub fn new(app: &App, response_data_bytes: usize) -> Navigation {
        let asked = Rc::new(Cell::new(None));
        let ask = |ask: Ask| {
            let asked = Rc::clone(&asked);
            move || asked.set(Some(ask))
        };
        let events = app.global::<PageEvents>();
        let open = Rc::clone(&asked);
        events.on_open_calendar(move |slot| {
            open.set(usize::try_from(slot).ok().map(Ask::Calendar));
        });
        events.on_open_cooking(ask(Ask::Cook));
        events.on_close(ask(Ask::Close));
        let list = app.global::<CookbookList>();
        list.on_previous(ask(Ask::Turn(false)));
        list.on_next(ask(Ask::Turn(true)));
        let cooking = CookingPages::new(app, response_data_bytes);
        Navigation {
            open: None,
            asked,
            calendar: Shown::new(),
            size: calendar_screen::room_and_line(app),
            placed: cooking.place(),
            cooking,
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

    /// Closes the open page, lets go of a Cook button that waits, and drops what a tap asked:
    /// another screen takes its place.
    pub fn close(&mut self) {
        self.shut();
        self.asked.set(None);
    }

    fn shut(&mut self) {
        self.open = None;
        self.cooking.view.close();
    }

    /// The request of `kind` ended: the page that waited for it opens at the next step, or has
    /// failed. `take` swaps the frame that came last, if one came since the last take, with the
    /// buffer it is given.
    pub fn ended(&mut self, kind: RequestKind, take: impl FnOnce(&mut Vec<u8>) -> bool) {
        self.cooking.ended(kind, take);
    }

    /// What the Cook button and the failure row say ([`cooking_frame::show`]). A cooking page
    /// is open while it shows one.
    pub fn cooking(&self) -> cooking::View {
        self.cooking.view
    }

    /// Serves what a tap asked since the last step and says what to draw at `now` (`at` on the
    /// monotonic clock), for `state` as `pack` words it. `posted` says the state is new since
    /// the last step: an open page looks again then, and otherwise only when its own time has
    /// come. `request` makes a request of the add-on and says whether it could; a tap on the
    /// Cook button calls it.
    ///
    /// The calendar page opens only with a clock and a calendar it may show.
    pub fn step(
        &mut self,
        state: Option<&DashState<'_>>,
        now: Option<UtcSeconds>,
        at: Instant,
        pack: Option<Strings<'_>>,
        posted: bool,
        request: impl FnOnce(RequestKind) -> bool,
    ) -> Draw {
        let was = self.open.map(|(open, _)| open);
        match self.asked.take() {
            Some(Ask::Calendar(slot)) if was.is_none() => {
                if self.look(slot, state, now, pack).is_some() {
                    // A Cook button that waits would open its page over this one.
                    self.cooking.view.close();
                    self.open = Some((Open::Calendar(slot), at));
                    return Draw::Opened;
                }
            }
            Some(Ask::Cook) if was.is_none() => self.cooking.tap(request),
            Some(Ask::Turn(forward)) if was == Some(Open::Cooking) => {
                self.cooking.turn(forward, pack);
            }
            Some(Ask::Close) => self.shut(),
            _ => {}
        }
        // The page the Cook button waited for has its copy.
        if self.open.is_none() && self.cooking.view.shown.is_some() {
            self.open = Some((Open::Cooking, at));
        }
        if self
            .open
            .is_some_and(|(_, touched)| at.saturating_duration_since(touched) >= IDLE_CLOSE)
        {
            self.shut();
        }
        let Some((open, _)) = self.open else {
            return if was.is_some() {
                Draw::Closed
            } else {
                Draw::Dashboard
            };
        };
        match open {
            Open::Calendar(slot) => {
                if !posted && !dashboard::needs_draw(self.due, self.looked, now) {
                    return Draw::Same;
                }
                match self.look(slot, state, now, pack) {
                    Some(true) => Draw::Changed,
                    Some(false) => Draw::Same,
                    None => {
                        self.shut();
                        Draw::Closed
                    }
                }
            }
            Open::Cooking => {
                let place = self.cooking.place();
                let moved = std::mem::replace(&mut self.placed, place) != place;
                let opened = was.is_none();
                // A state may change how the time in the frame is written.
                if !opened
                    && !moved
                    && !posted
                    && !dashboard::needs_draw(self.due, self.looked, now)
                {
                    return Draw::Same;
                }
                // The minute in the frame.
                (self.due, self.looked) = (now.map(UtcSeconds::next_minute), now);
                if opened { Draw::Opened } else { Draw::Changed }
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

    /// Makes `app` show the open page as the last step kept it: a cooking page in `pack`'s
    /// words, with `clock` in its frame.
    pub fn show(&mut self, app: &App, pack: Option<Strings<'_>>, clock: &ClockText) {
        match self.open {
            Some((Open::Calendar(_), _)) => {
                app.set_view(View::CalendarPage);
                self.calendar.apply(app);
            }
            Some((Open::Cooking, _)) => {
                app.set_view(View::CookbookPage);
                cooking_frame::show_clock(app, clock);
                self.cooking.show(app, pack);
            }
            None => {}
        }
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

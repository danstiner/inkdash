//! Which page is open over the dashboard: what opens and closes it, and what to draw of it.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use localepack::Strings;
use protocol::{DashState, Request, Response, UtcMillis, UtcSeconds};
use slint::ComponentHandle;

use crate::calendar_screen::{self, Shown};
use crate::cook::{self, Cook};
use crate::cooking::Page;
use crate::dashboard::ClockText;
use crate::recipe_page::Column;
use crate::{
    App, PageEvents, Picker, Recipe, View, calendar_page, cooking, cooking_frame, dashboard, slots,
};

/// How long an open page may go untouched before it closes.
pub const IDLE_CLOSE: Duration = Duration::from_secs(60 * 60);

/// What a tap asked.
#[derive(Clone, Copy)]
enum Ask {
    /// The calendar page of the widget in this slot.
    Calendar(usize),
    /// The Cook button: the picker.
    Cook,
    /// The picker's row at this place on its page.
    Pick(usize),
    /// The picker's pager, forward or not.
    Turn(bool),
    /// The open recipe's ingredient at this index.
    Tick(usize),
    /// A pager of the recipe page, forward or not.
    TurnColumn(Column, bool),
    Back,
    Close,
}

/// The page that is open.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    /// The calendar page of the widget in this slot.
    Calendar(usize),
    /// The cooking page that the cooking rules show.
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
/// widget opens its slot's page, and a tap on the Cook button the picker, by the rules of
/// [`cooking`]. The page's Close, an hour without a touch, or a slot that no longer holds a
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
    /// When the open page next changes by itself, and the instant of its last look.
    due: Option<UtcSeconds>,
    looked: Option<UtcSeconds>,
    cook: Cook,
    /// The cooking page's place as of the last step.
    placed: cook::Place,
}

impl Navigation {
    /// No page open. Listens to `app`'s `PageEvents` and its picker. `bulk` is the most bytes
    /// a cookbook's frame has.
    pub fn new(app: &App, bulk: usize) -> Navigation {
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
        events.on_back(ask(Ask::Back));
        events.on_close(ask(Ask::Close));
        let picker = app.global::<Picker>();
        let picked = Rc::clone(&asked);
        picker.on_picked(move |row| picked.set(usize::try_from(row).ok().map(Ask::Pick)));
        picker.on_previous(ask(Ask::Turn(false)));
        picker.on_next(ask(Ask::Turn(true)));
        let recipe = app.global::<Recipe>();
        let ticked = Rc::clone(&asked);
        recipe.on_ticked(move |index| ticked.set(usize::try_from(index).ok().map(Ask::Tick)));
        recipe.on_ingredients_previous(ask(Ask::TurnColumn(Column::Ingredients, false)));
        recipe.on_ingredients_next(ask(Ask::TurnColumn(Column::Ingredients, true)));
        recipe.on_steps_previous(ask(Ask::TurnColumn(Column::Steps, false)));
        recipe.on_steps_next(ask(Ask::TurnColumn(Column::Steps, true)));
        let cook = Cook::new(app, bulk);
        Navigation {
            open: None,
            asked,
            calendar: Shown::new(),
            size: calendar_screen::room_and_line(app),
            due: None,
            looked: None,
            placed: cook.place(),
            cook,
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
        self.cook.view.close();
    }

    /// The add-on's answer to a request. A frame that came with it goes to
    /// [`arrived`](Self::arrived) first, or the answer lets go of a page about to open.
    pub fn answered(&mut self, response: Response) {
        self.cook.answered(response);
    }

    /// A bulk frame came: the page that waits for it opens at the next step.
    pub fn arrived(&mut self, frame: &[u8]) {
        self.cook.arrived(frame);
    }

    /// The next request to send, if any. Call after a step until it gives none.
    pub fn take_unsent(&mut self) -> Option<Request> {
        self.cook.take_unsent()
    }

    /// Whether a page is open.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// What the Cook button and the failure row say ([`cooking_frame::show`]).
    pub fn cooking(&self) -> cooking::View {
        self.cook.view
    }

    /// Serves what a tap asked since the last step and says what to draw at `now` (`at` on the
    /// monotonic clock), for `state` as `pack` words it. `posted` says the state is new since
    /// the last step: an open page looks again then, and otherwise only when its own time has
    /// come. `read` copies the cached frame of a cooking page, if there is one, into the empty
    /// buffer; it is called for a tap that opens one.
    ///
    /// The calendar page opens only with a clock and a calendar it may show.
    pub fn step(
        &mut self,
        state: Option<&DashState<'_>>,
        now: Option<UtcSeconds>,
        at: Instant,
        pack: Option<Strings<'_>>,
        posted: bool,
        read: impl FnOnce(Page, &mut Vec<u8>),
    ) -> Draw {
        let was = self.open.map(|(open, _)| open);
        self.cook.tick(at);
        match self.asked.take() {
            Some(Ask::Calendar(slot)) if was.is_none() => {
                if self.look(slot, state, now, pack).is_some() {
                    // A Cook button that waits would open the picker over it.
                    self.cook.view.close();
                    self.open = Some((Open::Calendar(slot), at));
                    return Draw::Opened;
                }
            }
            Some(Ask::Cook) if was.is_none() => {
                self.cook.tap(at, |into| read(Page::Picker, into));
            }
            Some(Ask::Close) => self.shut(),
            Some(ask) if was == Some(Open::Cooking) => {
                // The failure row goes at the next tap in the frame.
                self.cook.view.failed = None;
                match ask {
                    Ask::Pick(row) => self.cook.pick(row, pack, at, read),
                    Ask::Turn(forward) => self.cook.turn(forward, pack),
                    Ask::Tick(index) => self.cook.ticked(index),
                    Ask::TurnColumn(column, forward) => self.cook.turn_column(column, forward),
                    Ask::Back => self.cook.back(),
                    _ => {}
                }
            }
            _ => {}
        }
        // A tap opened it from the cache, or its frame came.
        if self.open.is_none() && self.cook.view.shown.is_some() {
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
                let place = self.cook.place();
                let old = std::mem::replace(&mut self.placed, place);
                let moved = old != place;
                // The picker and a recipe take each other's place whole.
                let opened = was.is_none() || old.0.shown != place.0.shown;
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
                match self.cook.view.shown {
                    Some(Page::Recipe(_)) => app.set_view(View::Recipe),
                    _ => app.set_view(View::Picker),
                }
                cooking_frame::show_clock(app, clock);
                self.cook.show(app, pack);
            }
            None => {}
        }
    }

    /// How long from `now` (`at` on the monotonic clock) until the open page next changes by
    /// itself or closes for being idle, or a request runs out of time, whichever is first;
    /// none with no page open and no request waiting.
    pub fn wait(&self, now: Option<UtcMillis>, at: Instant) -> Option<Duration> {
        let close = self.open.map(|(_, touched)| touched + IDLE_CLOSE);
        let change_in = self
            .open
            .and(self.due)
            .zip(now)
            .map(|(due, now)| dashboard::wait_until(due, now));
        [close, self.cook.expires_at()]
            .into_iter()
            .flatten()
            .map(|ends| ends.saturating_duration_since(at))
            .chain(change_in)
            .min()
    }
}

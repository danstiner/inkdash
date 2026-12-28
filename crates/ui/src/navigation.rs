//! Which page is open over the dashboard: what opens and closes it, and what to draw of it.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use localepack::Strings;
use protocol::{DashState, RequestKind, UtcMillis, UtcSeconds};
use render::Direction;
use slint::ComponentHandle;

use crate::calendar_screen::{self, Shown};
use crate::cooking::Source;
use crate::cooking_pages::{self, CookingPages};
use crate::dashboard::ClockText;
use crate::recipe_page::Column;
use crate::{
    App, CookbookList, CookingPlacement, Grid, PageEvents, PageFrame, Recipe, RecipePlacement,
    View, calendar_page, cooking, cooking_frame, dashboard, slots, weather_page, weather_screen,
};

/// How long an open page may go untouched before it closes.
pub const IDLE_CLOSE: Duration = Duration::from_secs(60 * 60);

/// What a tap asked.
#[derive(Clone, Copy)]
enum Ask {
    /// A widget's page.
    Open(Open),
    /// The Cook button: the cookbook page.
    Cook,
    /// The cookbook page's pager, forward or not.
    Turn(bool),
    /// The row at this place on the cookbook page's page: its recipe.
    Pick(usize),
    /// The open recipe's ingredient at this index.
    Tick(usize),
    /// The chip at this place on the open recipe's method page: its timer.
    Start(usize),
    /// A pager of the recipe page, forward or not.
    TurnColumn(Column, bool),
    /// Up: from a recipe to the cookbook page, and from any other page to the dashboard.
    Up,
    Close,
}

/// The page that is open.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    /// The calendar page of the widget in this slot.
    Calendar(usize),
    Weather,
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
/// widget opens its slot's page, a tap on the weather its page, and a tap on the Cook button the
/// cookbook page, where a tap on a row opens its recipe, both by the rules of [`cooking`]. The
/// page's Close, Up from a page with none above it, an hour without a touch, or a state that no
/// longer holds what the page may show closes it.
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
    weather: weather_screen::Shown,
    /// The calendar page's room and line, from the app's tokens.
    size: (u16, u16),
    cooking: CookingPages,
    /// A cooking page's main area, px from the app's tokens: its top, its right edge, and
    /// where a recipe's method starts.
    main: [f32; 3],
    /// The cooking page's place as of the last step.
    placed: cooking_pages::Place,
    /// When the open page next changes by itself, and the instant of its last look.
    due: Option<UtcSeconds>,
    looked: Option<UtcSeconds>,
}

impl Navigation {
    /// No page open. Listens to `app`'s `PageEvents` and its cooking pages.
    /// `response_data_bytes` is the most bytes a cookbook's or a recipe's frame has.
    pub fn new(app: &App, response_data_bytes: usize) -> Navigation {
        let asked = Rc::new(Cell::new(None));
        let ask = |ask: Ask| {
            let asked = Rc::clone(&asked);
            move || asked.set(Some(ask))
        };
        let events = app.global::<PageEvents>();
        let open = Rc::clone(&asked);
        events.on_open_calendar(move |slot| {
            let slot = usize::try_from(slot).ok();
            open.set(slot.map(|slot| Ask::Open(Open::Calendar(slot))));
        });
        events.on_open_weather(ask(Ask::Open(Open::Weather)));
        events.on_open_cooking(ask(Ask::Cook));
        events.on_up(ask(Ask::Up));
        events.on_close(ask(Ask::Close));
        let index = |ask: fn(usize) -> Ask| {
            let asked = Rc::clone(&asked);
            move |index: i32| asked.set(usize::try_from(index).ok().map(ask))
        };
        let list = app.global::<CookbookList>();
        list.on_picked(index(Ask::Pick));
        list.on_previous(ask(Ask::Turn(false)));
        list.on_next(ask(Ask::Turn(true)));
        let recipe = app.global::<Recipe>();
        recipe.on_ticked(index(Ask::Tick));
        recipe.on_chip_tapped(index(Ask::Start));
        recipe.on_ingredients_previous(ask(Ask::TurnColumn(Column::Ingredients, false)));
        recipe.on_ingredients_next(ask(Ask::TurnColumn(Column::Ingredients, true)));
        recipe.on_steps_previous(ask(Ask::TurnColumn(Column::Steps, false)));
        recipe.on_steps_next(ask(Ask::TurnColumn(Column::Steps, true)));
        let cooking = CookingPages::new(app, response_data_bytes);
        let margin = app.global::<Grid>().get_margin();
        let main = [
            app.global::<PageFrame>().get_content_y(),
            margin + app.global::<CookingPlacement>().get_main_width(),
            margin + app.global::<RecipePlacement>().get_method_x(),
        ];
        Navigation {
            open: None,
            asked,
            calendar: Shown::new(),
            weather: weather_screen::Shown::new(),
            size: calendar_screen::room_and_line(app),
            placed: cooking.place(),
            cooking,
            main,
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

    /// A swipe that began at `start` asks what a control of the open cooking page does. Up or
    /// down from the main area is the pager of the list under `start`: a recipe's column, or
    /// the cookbook's page. To the right from the header over the main area is Up.
    pub fn swiped(&mut self, direction: Direction, start: (u16, u16)) {
        let (x, y) = (f32::from(start.0), f32::from(start.1));
        let [top, right, method] = self.main;
        if !matches!(self.open, Some((Open::Cooking, _))) || x >= right {
            return;
        }
        let ask = match direction {
            Direction::Right if y < top => Ask::Up,
            Direction::Up | Direction::Down if y >= top => {
                let forward = direction == Direction::Up;
                match self.cooking.view.shown {
                    Some(cooking::Page::Recipe(_)) if x < method => {
                        Ask::TurnColumn(Column::Ingredients, forward)
                    }
                    Some(cooking::Page::Recipe(_)) => Ask::TurnColumn(Column::Steps, forward),
                    _ => Ask::Turn(forward),
                }
            }
            _ => return,
        };
        self.asked.set(Some(ask));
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
    /// failed, an open page shows a fresh copy that came, and a chip that waited for its timer
    /// lets go. `take` swaps the frame that came for the request, if one came, with the buffer
    /// it is given.
    pub fn ended(&mut self, kind: RequestKind, take: impl FnOnce(&mut Vec<u8>) -> bool) {
        self.cooking.ended(kind, take);
    }

    /// The frames the cooking pages hold ([`CookingPages::held`]).
    pub fn held(&self) -> impl Iterator<Item = cooking_pages::Held<'_>> {
        self.cooking.held()
    }

    /// What the Cook button and the failure row say ([`cooking_frame::show`]). A cooking page
    /// is open while it shows one.
    pub fn cooking(&self) -> cooking::View {
        self.cooking.view
    }

    /// Serves what a tap asked since the last step and says what to draw at `now` (`at` on the
    /// monotonic clock), for `state` as `pack` words it. `posted` says the state is new since
    /// the last step: an open page looks again then, and otherwise only when its own time has
    /// come. A tap that opens a cooking page takes its copy from `source`.
    ///
    /// A widget's page opens only with a clock and data it may show.
    pub fn step(
        &mut self,
        state: Option<&DashState<'_>>,
        now: Option<UtcSeconds>,
        at: Instant,
        pack: Option<Strings<'_>>,
        posted: bool,
        source: &mut impl Source,
    ) -> Draw {
        let was = self.open.map(|(open, _)| open);
        match self.asked.take() {
            Some(Ask::Open(open)) if was.is_none() => {
                if self.look(open, state, now, pack).is_some() {
                    // A Cook button that waits would open its page over this one.
                    self.cooking.view.close();
                    self.open = Some((open, at));
                    return Draw::Opened;
                }
            }
            Some(Ask::Cook) if was.is_none() => self.cooking.tap(source),
            Some(Ask::Close) => self.shut(),
            Some(Ask::Up) => {
                if !self.cooking.up() {
                    self.shut();
                }
            }
            Some(ask) if was == Some(Open::Cooking) => match ask {
                Ask::Turn(forward) => self.cooking.turn(forward, pack),
                Ask::Pick(row) => self.cooking.pick(row, pack, source),
                Ask::Tick(index) => self.cooking.ticked(index),
                Ask::Start(index) => self.cooking.start(index, source),
                Ask::TurnColumn(column, forward) => self.cooking.turn_column(column, forward),
                Ask::Open(_) | Ask::Cook | Ask::Up | Ask::Close => {}
            },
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
            Open::Calendar(_) | Open::Weather => {
                if !posted && !dashboard::needs_draw(self.due, self.looked, now) {
                    return Draw::Same;
                }
                match self.look(open, state, now, pack) {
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
                let old = std::mem::replace(&mut self.placed, place);
                let moved = old != place;
                // The cookbook page and a recipe take each other's place whole.
                let opened = was.is_none() || old.0.shown != place.0.shown;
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

    /// Keeps what the widget's page `open` shows at `now` and when it next changes. Returns
    /// whether its texts changed, or none, keeping nothing, when there is no clock or no data that
    /// the page may show.
    fn look(
        &mut self,
        open: Open,
        state: Option<&DashState<'_>>,
        now: Option<UtcSeconds>,
        pack: Option<Strings<'_>>,
    ) -> Option<bool> {
        let (state, now) = state.zip(now)?;
        let locale = state.locale.as_ref();
        let zone = &state.context.tz;
        let (due, changed) = match open {
            Open::Calendar(slot) => {
                let calendar = slots::calendar(state, slot)?;
                let (room, line) = self.size;
                let page =
                    calendar_page::view(Some(&calendar), locale, pack, zone, now, room, line)?;
                (page.changes_at(), self.calendar.update(&page, locale))
            }
            Open::Weather => {
                let page = weather_page::view(&slots::weather(state)?, locale, pack, zone, now)?;
                (page.changes_at, self.weather.update(&page))
            }
            // Asked for a widget's page only.
            Open::Cooking => return None,
        };
        (self.due, self.looked) = (Some(due), Some(now));
        Some(changed)
    }

    /// Makes `app` show the open page as the last step kept it: a cooking page in `pack`'s
    /// words, with `clock` in its frame.
    pub fn show(&mut self, app: &App, pack: Option<Strings<'_>>, clock: &ClockText) {
        match self.open {
            Some((Open::Calendar(_), _)) => {
                app.set_view(View::CalendarPage);
                self.calendar.apply(app);
            }
            Some((Open::Weather, _)) => {
                app.set_view(View::WeatherPage);
                self.weather.apply(app);
            }
            Some((Open::Cooking, _)) => {
                app.set_view(match self.cooking.view.shown {
                    Some(cooking::Page::Recipe(_)) => View::RecipePage,
                    _ => View::CookbookPage,
                });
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

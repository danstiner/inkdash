//! Which full-screen page is open over the dashboard, when it closes, and what to draw of it.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use localepack::Strings;
use protocol::{DashState, UtcMillis, UtcSeconds};
use slint::ComponentHandle;

use crate::calendar_screen::{self, Shown};
use crate::{App, PageEvents, View, calendar_page, dashboard, slots};

/// How long an open page may go untouched before it closes.
pub const IDLE_CLOSE: Duration = Duration::from_secs(60 * 60);

/// The full-screen page open over the dashboard, if any, and when it was last touched.
///
/// One page is open at a time. The state belongs to the device alone and is never sent, so a
/// restart shows the dashboard. Every time is a `Duration` on the monotonic clock (since boot),
/// never a wall-clock time: a step of the wall clock can neither close a page nor keep one open.
/// Nothing here allocates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pages {
    idle: Duration,
    open: Option<(PageKind, Duration)>,
}

impl Pages {
    /// No page open; an open one closes after `idle` without a touch.
    pub const fn new(idle: Duration) -> Self {
        Pages { idle, open: None }
    }

    /// The open page, if any.
    pub const fn page(&self) -> Option<PageKind> {
        match self.open {
            Some((kind, _)) => Some(kind),
            None => None,
        }
    }

    /// Opens `kind` at monotonic time `now`, replacing the open page if there is one.
    pub fn open(&mut self, kind: PageKind, now: Duration) {
        self.open = Some((kind, now));
    }

    /// Closes the open page; nothing happens when none is open.
    pub fn close(&mut self) {
        self.open = None;
    }

    /// Restarts the idle time at `now` if a page is open, whatever was touched. Nothing
    /// happens when none is open, or when `now` is before the last touch.
    pub fn touched(&mut self, now: Duration) {
        if let Some((_, last)) = &mut self.open {
            *last = (*last).max(now);
        }
    }

    /// When the open page closes if it is not touched again, on the monotonic clock; `None`
    /// when none is open.
    pub fn closes_at(&self) -> Option<Duration> {
        self.open.map(|(_, last)| last.saturating_add(self.idle))
    }

    /// Closes the open page once `now` reaches [`closes_at`](Self::closes_at), and says whether
    /// it did.
    pub fn tick(&mut self, now: Duration) -> bool {
        let Some((_, last)) = self.open else {
            return false;
        };
        if now >= last.saturating_add(self.idle) {
            self.open = None;
            true
        } else {
            false
        }
    }
}

/// A kind of full-screen page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageKind {
    /// The four-day calendar of the widget in `slot`.
    Calendar { slot: usize },
}

/// What a tap asked of the pages.
#[derive(Clone, Copy)]
enum Ask {
    Open(PageKind),
    Close,
}

/// What [`Over::step`] asks the caller to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Draw {
    /// No page is open: the dashboard, as usual.
    Dashboard,
    /// A page closed: the dashboard, whole.
    Closed,
    /// A page opened: the page, whole ([`Over::show`]).
    Opened,
    /// The open page changed ([`Over::show`]).
    Changed,
    /// The open page is as it was: nothing.
    Same,
}

/// The page over the dashboard, as one app's taps open and close it: a tap on a calendar widget
/// opens that slot's calendar page, and the page's Close, an idle hour, or a slot that no longer
/// holds a calendar the page may show closes it.
pub struct Over {
    pages: Pages,
    /// What a tap asked, left by the app's callbacks for the next step.
    asked: Rc<Cell<Option<Ask>>>,
    calendar: Shown,
    /// The calendar page's room and line, from the app's tokens.
    size: (u16, u16),
    /// When the open page next changes by itself, and the instant of its last look.
    due: Option<UtcSeconds>,
    looked: Option<UtcSeconds>,
}

impl Over {
    /// No page open. Listens to `app`'s `PageEvents` and arms the controls that ask them.
    pub fn new(app: &App) -> Over {
        let asked = Rc::new(Cell::new(None));
        let events = app.global::<PageEvents>();
        let open = Rc::clone(&asked);
        events.on_open_calendar(move |slot| {
            let slot = usize::try_from(slot).ok();
            open.set(slot.map(|slot| Ask::Open(PageKind::Calendar { slot })));
        });
        let close = Rc::clone(&asked);
        events.on_close(move || close.set(Some(Ask::Close)));
        events.set_armed(true);
        Over {
            pages: Pages::new(IDLE_CLOSE),
            asked,
            calendar: Shown::new(),
            size: calendar_screen::room_and_line(app),
            due: None,
            looked: None,
        }
    }

    /// The open page, if any.
    pub fn page(&self) -> Option<PageKind> {
        self.pages.page()
    }

    /// A touch at monotonic time `mono`: the open page is not idle.
    pub fn touched(&mut self, mono: Duration) {
        self.pages.touched(mono);
    }

    /// Closes the open page and drops what a tap asked: another screen takes its place.
    pub fn close(&mut self) {
        self.pages.close();
        self.asked.set(None);
    }

    /// Serves what a tap asked since the last step and says what to draw at `now`, for `state`
    /// as `pack` words it. `posted` says the state is new since the last step: an open page
    /// looks again then, and otherwise only when its own time has come.
    ///
    /// A page opens only with a clock and a calendar it may show.
    pub fn step(
        &mut self,
        state: Option<&DashState<'_>>,
        now: Option<UtcSeconds>,
        mono: Duration,
        pack: Option<Strings<'_>>,
        posted: bool,
    ) -> Draw {
        let was_open = self.pages.page().is_some();
        match self.asked.take() {
            Some(Ask::Open(kind)) if !was_open => {
                if self.look(kind, state, now, pack).is_some() {
                    self.pages.open(kind, mono);
                    return Draw::Opened;
                }
            }
            Some(Ask::Close) => self.pages.close(),
            _ => {}
        }
        self.pages.tick(mono);
        let Some(kind) = self.pages.page() else {
            return if was_open {
                Draw::Closed
            } else {
                Draw::Dashboard
            };
        };
        if !posted && !dashboard::needs_draw(self.due, self.looked, now) {
            return Draw::Same;
        }
        match self.look(kind, state, now, pack) {
            Some(true) => Draw::Changed,
            Some(false) => Draw::Same,
            None => {
                self.pages.close();
                Draw::Closed
            }
        }
    }

    /// Keeps what the page `kind` shows at `now` and when it next changes. Returns whether its
    /// texts changed, or none, keeping nothing, when there is no clock or no calendar in its
    /// slot that the page may show.
    fn look(
        &mut self,
        kind: PageKind,
        state: Option<&DashState<'_>>,
        now: Option<UtcSeconds>,
        pack: Option<Strings<'_>>,
    ) -> Option<bool> {
        let PageKind::Calendar { slot } = kind;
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

    /// How long until the open page next changes by itself or closes for being idle, whichever
    /// is first; none when no page is open.
    pub fn wait(&self, now: Option<UtcMillis>, mono: Duration) -> Option<Duration> {
        let close_in = self.pages.closes_at()?.saturating_sub(mono);
        let change_in = self
            .due
            .zip(now)
            .map(|(due, now)| dashboard::wait_until(due, now));
        Some(change_in.map_or(close_in, |change_in| change_in.min(close_in)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn s(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    const CALENDAR: PageKind = PageKind::Calendar { slot: 2 };

    fn open_at(idle: Duration, at: Duration) -> Pages {
        let mut pages = Pages::new(idle);
        pages.open(CALENDAR, at);
        pages
    }

    #[test]
    fn starts_closed() {
        let mut pages = Pages::new(IDLE_CLOSE);
        assert_eq!(pages.page(), None);
        assert_eq!(pages.closes_at(), None);
        assert!(!pages.tick(s(10_000)));
    }

    #[test]
    fn opening_shows_the_page_and_sets_when_it_closes() {
        let pages = open_at(IDLE_CLOSE, s(100));
        assert_eq!(pages.page(), Some(CALENDAR));
        assert_eq!(pages.closes_at(), Some(s(100) + IDLE_CLOSE));
    }

    #[test]
    fn closes_when_the_idle_time_is_up() {
        let idle = s(900);
        // (now, closed by tick)
        let ms = Duration::from_millis;
        for (now, closed) in [
            (s(100), false),
            (s(100 + 899), false),
            (s(100 + 899) + ms(999), false),
            (s(100 + 900), true),
            (s(100 + 901), true),
        ] {
            let mut pages = open_at(idle, s(100));
            assert_eq!(pages.tick(now), closed, "at {now:?}");
            assert_eq!(pages.page().is_none(), closed, "at {now:?}");
        }
    }

    #[test]
    fn a_closed_page_stays_closed_and_ticks_say_so_once() {
        let mut pages = open_at(s(10), s(0));
        assert!(pages.tick(s(10)));
        assert!(!pages.tick(s(20)));
        assert_eq!(pages.closes_at(), None);
    }

    #[test]
    fn a_touch_restarts_the_idle_time() {
        let mut pages = open_at(s(60), s(0));
        pages.touched(s(50));
        assert_eq!(pages.closes_at(), Some(s(110)));
        assert!(!pages.tick(s(109)));
        assert!(pages.tick(s(110)));
    }

    #[test]
    fn a_second_open_replaces_the_first_and_restarts_the_idle_time() {
        let mut pages = open_at(s(60), s(0));
        pages.open(CALENDAR, s(40));
        assert_eq!(pages.closes_at(), Some(s(100)));
        assert!(!pages.tick(s(99)));
    }

    #[test]
    fn close_closes_and_is_harmless_when_none_is_open() {
        let mut pages = open_at(s(60), s(0));
        pages.close();
        assert_eq!(pages.page(), None);
        assert_eq!(pages.closes_at(), None);
        pages.close();
        assert_eq!(pages, Pages::new(s(60)));
    }

    #[test]
    fn a_touch_with_none_open_does_nothing() {
        let mut pages = Pages::new(s(60));
        pages.touched(s(5));
        assert_eq!(pages, Pages::new(s(60)));
        assert_eq!(pages.closes_at(), None);
    }

    #[test]
    fn time_going_backwards_neither_closes_early_nor_panics() {
        let mut pages = open_at(s(60), s(1000));
        assert!(!pages.tick(s(10)));
        assert!(!pages.tick(Duration::ZERO));
        assert_eq!(pages.page(), Some(CALENDAR));
        // A touch reported with a time before the last one leaves the idle time as it was.
        pages.touched(s(500));
        assert_eq!(pages.closes_at(), Some(s(1060)));
        assert!(!pages.tick(s(1059)));
        assert!(pages.tick(s(1060)));
    }

    #[test]
    fn the_largest_times_do_not_overflow() {
        let mut pages = open_at(Duration::MAX, Duration::MAX);
        assert_eq!(pages.closes_at(), Some(Duration::MAX));
        // It closes at the time `closes_at` names, even when that time is the largest there is.
        assert!(pages.tick(Duration::MAX));
    }
}

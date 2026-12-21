//! The production build's pages: the dashboard, which `Live` fills from the add-on and the
//! clock. `pages/gallery.rs` has the same interface.
//!
//! The loop wakes for a touch, a post from the link thread (`io::Waker`), a bare wake from it
//! (the clock was set) and the dashboard's next change by itself (`Live::wait`): the earliest
//! of the minute's end, if a clock is drawn, and the times its calendars and weather give.
//!
//! A tap on a calendar widget opens its page over the dashboard. While it is open the loop wakes
//! for the earlier of the page's next change by itself and its idle close, and the dashboard
//! draws nothing; closing draws the dashboard again, whole.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use protocol::{Date, UtcMillis, UtcSeconds};
use render::{Cleanup, Event, Runner};
use slint::ComponentHandle;
use ui::calendar_screen::{self, Shown as CalendarPage};
use ui::calendar_widget::Shown as Calendars;
use ui::clock::Widest;
use ui::dashboard::{self, ClockText, Seen};
use ui::pages::{self, IDLE_CLOSE, PageKind, Pages};
use ui::slots::Layout;
use ui::weather_widget::Shown;
use ui::{PageEvents, View};

use crate::clock;
use crate::device::Device;
use crate::fonts;
use crate::io::Io;
use crate::live::Update;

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

/// What a tap asked of the pages, left by the app's callbacks for the next `poll`.
#[derive(Clone, Copy)]
enum Ask {
    OpenCalendar(usize),
    Close,
}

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
    /// When the dashboard next changes by itself, as of the last look (`next_change`). None
    /// before a state and a clock reading, and when no widget changes with time alone.
    due: Option<UtcSeconds>,
    /// The instant of the last look, by the clock.
    looked: Option<UtcSeconds>,
    /// The local day of the last cleanup, or of the first look.
    cleaned: Option<Date>,
    /// The open page, by the monotonic clock of `started`.
    pages: Pages,
    started: Instant,
    asked: Rc<Cell<Option<Ask>>>,
    /// The calendar page's texts, the ones on the panel while it is open.
    page: CalendarPage,
    /// When the open page next changes by itself, and the instant of its last look, both as of
    /// that look.
    page_due: Option<UtcSeconds>,
    page_looked: Option<UtcSeconds>,
    /// The dashboard is to be drawn whole: a page just closed over it.
    back: bool,
}

impl Live {
    pub fn new(runner: &mut Runner<ui::App, Device>) -> Live {
        let widest = Widest::new(runner.next().measure_clock_digits());
        let weather = Shown::new();
        let calendars = Calendars::new(runner.next(), fonts::strings());
        let asked = Rc::new(Cell::new(None));
        let events = runner.next().global::<PageEvents>();
        let open = Rc::clone(&asked);
        events.on_open_calendar(move |slot| {
            open.set(usize::try_from(slot).ok().map(Ask::OpenCalendar));
        });
        let close = Rc::clone(&asked);
        events.on_close(move || close.set(Some(Ask::Close)));
        events.set_armed(true);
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
            due: None,
            looked: None,
            cleaned: None,
            pages: Pages::new(IDLE_CLOSE),
            started: Instant::now(),
            asked,
            page: CalendarPage::new(),
            page_due: None,
            page_looked: None,
            back: false,
        }
    }

    /// A touch: the open page, if any, is not idle.
    pub fn touched(&mut self) {
        self.pages.touched(self.started.elapsed());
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
        let mono = self.started.elapsed();
        match self.asked.take() {
            Some(Ask::OpenCalendar(slot)) => self.open_calendar(runner, slot, now, mono),
            Some(Ask::Close) if self.pages.page().is_some() => {
                self.pages.close();
                self.back = true;
            }
            _ => {}
        }
        if self.pages.tick(mono) {
            log::debug!("page: closed after {IDLE_CLOSE:?} untouched");
            self.back = true;
        }
        if let Some(PageKind::Calendar { slot }) = self.pages.page() {
            self.poll_page(runner, slot, now, posted);
            if self.pages.page().is_some() {
                return;
            }
        }
        // Read after the take: a post that ends the mark has cleared it already.
        let offline = io.offline();
        let updating = io.updating();
        let battery = io.mark();
        let marked =
            offline != self.offline || updating != self.updating || battery != self.battery;
        let timed = self.stated
            && dashboard::needs_draw(self.due, self.looked, now.map(UtcMillis::seconds));
        let back = std::mem::take(&mut self.back);
        if !posted && !timed && !marked && !back {
            return;
        }
        let state = self.held.state();
        let seen = Seen {
            state: state.as_ref(),
            now,
            offline,
            updating,
            battery,
        };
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
        if text == self.drawn && !marked && !weather && !relaid && !calendar && !back {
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
        let mut show = |app: &ui::App| dashboard::show(app, &seen, widest, shown, calendars);
        if back {
            let draw = |app: &ui::App| {
                app.set_view(View::Dashboard);
                show(app);
            };
            if crate::CLEAR_GHOST {
                runner.redraw_clearing(draw);
            } else {
                runner.redraw(draw);
            }
        } else {
            runner.change(show);
        }
        let ms = t.elapsed().as_millis();
        // One render serves every cause, and each says so: a state that clears the mark and a
        // tick that coincides with it show up as separate lines.
        if back {
            log::debug!("dashboard: render {ms} ms, after a page");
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
        // After a page the dashboard was drawn whole, so it needs no cleanup.
        if midnight && !back {
            // One pass: the digits and the names, and with them everything left in DU or black
            // and white since the last night.
            let clock = dashboard::clock_slot(runner.next());
            match runner.clean_up(&[clock]) {
                Cleanup::Areas(n) => log::debug!("midnight cleanup: {n} areas"),
                Cleanup::Whole => log::debug!("midnight cleanup: whole screen"),
            }
        }
    }

    /// Opens the calendar page of `slot`, drawn whole, when the state holds a calendar there
    /// that the page may show and the clock is set; otherwise nothing happens.
    fn open_calendar(
        &mut self,
        runner: &mut Runner<ui::App, Device>,
        slot: usize,
        now: Option<UtcMillis>,
        mono: Duration,
    ) {
        let (Some(now), None) = (now, self.pages.page()) else {
            return;
        };
        let size = calendar_screen::room_and_line(runner.next());
        let Some(state) = self.held.state() else {
            return;
        };
        let Some(look) = self
            .page
            .look(&state, slot, now.seconds(), fonts::strings(), size)
        else {
            return;
        };
        self.pages.open(PageKind::Calendar { slot }, mono);
        // Once per open: the page shows what is held now, and a changed state redraws it.
        crate::net::ask_refresh();
        self.page_due = Some(look.due);
        self.page_looked = Some(now.seconds());
        let page = &mut self.page;
        let t = Instant::now();
        runner.controller().refresh_temperature();
        let draw = |app: &ui::App| {
            app.set_view(View::CalendarPage);
            page.apply(app);
        };
        if crate::CLEAR_GHOST {
            runner.redraw_clearing(draw);
        } else {
            runner.redraw(draw);
        }
        log::debug!(
            "calendar page {slot}: render {} ms",
            t.elapsed().as_millis()
        );
    }

    /// Draws what the open calendar page of `slot` says now, when the state was posted or the
    /// page's own time came, and closes the page when its slot has no calendar to show.
    fn poll_page(
        &mut self,
        runner: &mut Runner<ui::App, Device>,
        slot: usize,
        now: Option<UtcMillis>,
        posted: bool,
    ) {
        let at = now.map(UtcMillis::seconds);
        // As the dashboard's: the page looks again when its time comes or the clock was set
        // back from the last look.
        if !posted && !dashboard::needs_draw(self.page_due, self.page_looked, at) {
            return;
        }
        let size = calendar_screen::room_and_line(runner.next());
        let look = at
            .zip(self.held.state())
            .and_then(|(at, state)| self.page.look(&state, slot, at, fonts::strings(), size));
        let Some(look) = look else {
            log::debug!("calendar page {slot}: nothing to show, closed");
            self.pages.close();
            self.back = true;
            return;
        };
        self.page_due = Some(look.due);
        self.page_looked = at;
        if look.changed {
            let page = &mut self.page;
            let t = Instant::now();
            runner.controller().refresh_temperature();
            runner.change(|app| page.apply(app));
            log::debug!(
                "calendar page {slot}: render {} ms",
                t.elapsed().as_millis()
            );
        }
    }

    /// How long the loop may wait with nothing to do: until the dashboard next changes by
    /// itself, by the clock as it is now. A change that is due waits no time, and with none
    /// due the wait ends only with a wake. It is never longer than `IDLE`. While a page is
    /// open, the earlier of its next change and its idle close.
    pub fn wait(&self) -> Duration {
        if self.pages.page().is_some() {
            let close_in = self
                .pages
                .closes_at()
                .map(|at| at.saturating_sub(self.started.elapsed()));
            let change_in = self
                .page_due
                .zip(clock::now())
                .map(|(due, now)| dashboard::wait_until(due, now));
            return pages::next_wake(change_in, close_in).map_or(IDLE, |(_, wait)| wait.min(IDLE));
        }
        match (self.due, clock::now()) {
            (Some(due), Some(now)) => dashboard::wait_until(due, now).min(IDLE),
            _ => IDLE,
        }
    }
}

/// A wait that ends only with a wake. An hour, for `pthread_cond_timedwait` counts the wait
/// in milliseconds of a 32-bit `long` (24 days at most) and a larger one wraps and returns at once.
const IDLE: Duration = Duration::from_secs(3600);

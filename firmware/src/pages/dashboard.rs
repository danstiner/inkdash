//! The production build's pages: the dashboard, which `Live` fills from the add-on and the
//! clock. `pages/gallery.rs` has the same interface.
//!
//! The loop wakes for a touch, a post from the link thread (`io::Waker`), a bare wake from it
//! (the clock was set) and the dashboard's next change by itself (`Live::wait`): the earliest
//! of the minute's end, if a clock is drawn, and the times its calendars and weather give.
//!
//! A tap on the Cook button opens the picker over the dashboard (`ui::cook` has the rules): at
//! once on the cookbook in memory, else when the add-on's arrives. The cookbook is loaded from
//! the flash cache once, at start; after that memory is the only copy shown, and each cookbook
//! that arrives replaces it and is written to the cache when the panel is idle. While a page
//! is open the dashboard draws nothing, and the loop wakes for the earliest of the page's
//! change, its idle close, the asks' time limits and the cache's next sector; closing draws
//! the dashboard again, whole. Recipes are not cached here: that comes with the recipe page.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use protocol::cooking::Cookbook;
use protocol::{Date, Read, TimeZone, ToDevice, UtcMillis, UtcSeconds, decode};
use render::{Cleanup, Event, Runner};
use slint::ComponentHandle;
use ui::calendar_widget::Shown as Calendars;
use ui::clock::Widest;
use ui::cook::{Cook, Fate, Reaction};
use ui::cooking::Time;
use ui::dashboard::{self, ClockText, Seen};
use ui::picker::Scope;
use ui::picker_page::{LIST_ROWS, Shown as PickerPage};
use ui::slots::Layout;
use ui::weather_widget::Shown;
use ui::{Cooking, Picker, View};

use crate::clock;
use crate::device::Device;
use crate::flash_cache::Store;
use crate::fonts;
use crate::io::Io;
use crate::live::{BULK_BYTES, Bulk, Update};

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

/// What a tap asked of the cooking pages, left by the app's callbacks for the next `poll`.
#[derive(Clone, Copy)]
enum Ask {
    Cook,
    Close,
    Back,
    Previous,
    Next,
    Planned,
    Picked(usize),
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
    /// The Cook button's flow, on the monotonic clock of `started`.
    cook: Cook,
    started: Instant,
    asked: Rc<Cell<Option<Ask>>>,
    /// The flash cache; none when it could not be opened.
    store: Option<Store>,
    /// The bulk message just taken from the link.
    incoming: Bulk,
    /// The cookbook the picker shows, as its frame's bytes, in a buffer made at start.
    book: Vec<u8>,
    book_len: usize,
    /// `book` is newer than the cache's cookbook and waits to be written.
    book_dirty: bool,
    /// A cookbook that came while the picker was open and touched waits in `incoming`, which
    /// is then left alone (no bulk message is taken, nothing is read into it) until the page
    /// closes: rows never shift under a finger.
    pending: bool,
    /// What each row of the list on the panel opens, as of the last draw.
    opens: [Option<Scope>; LIST_ROWS],
    /// The picker is on the panel.
    on_panel: bool,
    /// The picker's texts, the ones on the panel while it is open.
    picker: PickerPage,
    /// When the open page next changes by itself, and the instant of its last look.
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
        connect(runner.next(), &asked);
        let mut store = Store::open();
        let mut incoming = Bulk::new();
        let mut book = vec![0; BULK_BYTES];
        let book_len = load_cookbook(store.as_mut(), &mut incoming, &mut book);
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
            cook: Cook::new(fresh_seq()),
            started: Instant::now(),
            asked,
            store,
            incoming,
            book,
            book_len,
            book_dirty: false,
            pending: false,
            opens: [None; LIST_ROWS],
            on_panel: false,
            picker: PickerPage::new(),
            page_due: None,
            page_looked: None,
            back: false,
        }
    }

    /// A touch: the open page is not idle.
    pub fn touched(&mut self) {
        self.cook.touched(self.started.elapsed());
    }

    /// Does one sector of the cache's write, if one is open, and begins the write of the
    /// cookbook in memory first if it is newer than the cache's; says whether it did a sector.
    /// A cookbook that arrives during a write only marks `book` dirty again, so it is next.
    pub fn write_step(&mut self) -> bool {
        let Some(store) = self.store.as_mut() else {
            return false;
        };
        if self.book_dirty && !store.writing() && store.offer(&self.book[..self.book_len], None) {
            self.book_dirty = false;
        }
        if store.writing() {
            store.step();
            true
        } else {
            false
        }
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
        let reaction = self.cook_poll(io, now, posted);
        if self.cook.open() {
            self.poll_page(runner, now, posted, reaction);
            return;
        }
        match reaction {
            // Back to the dashboard only if the picker was on the panel.
            Reaction::Closed => self.back = std::mem::take(&mut self.on_panel),
            Reaction::Update => self.draw_frame(runner),
            _ => {}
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
        let (frame, waiting) = (*self.cook.frame(), self.cook.waiting());
        let mut show = |app: &ui::App| {
            dashboard::show(app, &seen, widest, shown, calendars);
            frame.apply(app, fonts::strings(), waiting);
        };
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

    /// The cooking pages' part of a cycle: ends the asks that were answered or ran out, takes
    /// the bulk message, does what a tap asked, closes an idle page, and puts the asks on their
    /// way. Says what the panel must do of it.
    fn cook_poll(&mut self, io: &Io, now: Option<UtcMillis>, posted: bool) -> Reaction {
        let time = self.time();
        let mut reaction = Reaction::Nothing;
        while let Some(acted) = io.next_acted() {
            reaction = reaction.max(self.cook.acted(acted, time));
        }
        reaction = reaction.max(self.cook.expire(time));
        if posted
            && let Some(state) = self.held.state()
            && !Layout::of(Some(&state)).has_cook()
        {
            reaction = reaction.max(self.cook.button_lost());
        }
        if let Some(ask) = self.asked.take() {
            reaction = reaction.max(self.ask(ask, now, time));
        }
        reaction = reaction.max(self.cook.idle(time.up));
        self.take_pending();
        reaction = reaction.max(self.take_bulk(io, time));
        let actions = io.actions();
        while let Some((act, expires)) = self.cook.outgoing() {
            if let Err(why) = actions.put(act, expires) {
                log::warn!("ask {act:?} not sent: {why:?}");
            }
        }
        reaction
    }

    /// Once the page is closed, the cookbook that waited in `incoming` replaces the one in
    /// memory and waits to be cached.
    fn take_pending(&mut self) {
        if self.pending && !self.cook.open() {
            self.pending = false;
            self.keep_incoming();
        }
    }

    /// Takes the link's bulk message, if there is one and none waits. A cookbook replaces the
    /// one in memory (it arrived later, so it is newer) and waits to be cached, unless the
    /// open page is touched: that page keeps its copy, and the new one waits in `incoming`.
    fn take_bulk(&mut self, io: &Io, time: Time) -> Reaction {
        // Later messages wait in the mailbox, where a newer one replaces them.
        if self.pending || !io.take_bulk(&mut self.incoming) {
            return Reaction::Nothing;
        }
        let Ok(Read::Message(ToDevice::Cookbook(book))) = decode::<ToDevice>(&self.incoming.bytes)
        else {
            return Reaction::Nothing;
        };
        let same_rev =
            cookbook(&self.book[..self.book_len]).is_some_and(|held| held.rev == book.rev);
        let reaction = self.cook.cookbook(book.rev, time.up);
        match ui::cook::fate(reaction, self.cook.open(), same_rev) {
            Fate::Drop => {}
            Fate::Wait => self.pending = true,
            Fate::Keep => self.keep_incoming(),
        }
        reaction
    }

    /// Copies the cookbook in `incoming` into `book`, to be cached.
    fn keep_incoming(&mut self) {
        let len = self.incoming.bytes.len();
        self.book[..len].copy_from_slice(&self.incoming.bytes);
        self.book_len = len;
        self.book_dirty = self.store.is_some();
    }

    /// Does what a tap on the cooking pages asked.
    fn ask(&mut self, ask: Ask, now: Option<UtcMillis>, time: Time) -> Reaction {
        match ask {
            Ask::Cook => {
                let held = {
                    let state = self.held.state();
                    let book = cookbook(&self.book[..self.book_len]);
                    ui::cook::held(
                        book.as_ref(),
                        state.as_ref().map(|s| &s.context.tz),
                        now.map(UtcMillis::seconds),
                    )
                };
                self.cook.tap(held, time)
            }
            Ask::Close => self.cook.close(),
            // A meal's recipe opens with the recipe page.
            Ask::Planned => self.cook.no_list(),
            Ask::Back => self.cook.go_back(),
            // What a row opens is what the last draw put there, not what a look now would.
            Ask::Picked(i) => match self.opens.get(i).copied().flatten() {
                Some(scope) => self.cook.open_list(scope),
                None => self.cook.no_list(),
            },
            Ask::Previous | Ask::Next => {
                let state = self.held.state();
                let zone = state.as_ref().map_or(UTC, |s| s.context.tz);
                let at = now.map_or(UtcSeconds(0), UtcMillis::seconds);
                let book = cookbook(&self.book[..self.book_len]);
                match self.cook.look(book.as_ref(), &zone, at, fonts::strings()) {
                    Some(look) => self.cook.turn(&look, matches!(ask, Ask::Next)),
                    None => Reaction::Nothing,
                }
            }
        }
    }

    /// The monotonic clocks a call of the cooking rules reads.
    fn time(&self) -> Time {
        Time {
            steady: Instant::now(),
            up: self.started.elapsed(),
        }
    }

    /// Draws the Cook button's pressed look and failure row on the dashboard.
    fn draw_frame(&mut self, runner: &mut Runner<ui::App, Device>) {
        let (frame, waiting) = (*self.cook.frame(), self.cook.waiting());
        runner.change(|app| frame.apply(app, fonts::strings(), waiting));
    }

    /// With the picker open: draws it whole when it just opened, or what changed in it when a
    /// tap, a post or its own time says so; and closes on `Closed`.
    fn poll_page(
        &mut self,
        runner: &mut Runner<ui::App, Device>,
        now: Option<UtcMillis>,
        posted: bool,
        reaction: Reaction,
    ) {
        let at = now.map(UtcMillis::seconds);
        let timed = dashboard::needs_draw(self.page_due, self.page_looked, at);
        if !self.on_panel {
            // Open but not drawn yet: the whole screen.
            self.draw_picker(runner, true, now);
        } else if reaction != Reaction::Nothing || posted || timed {
            self.draw_picker(runner, false, now);
        }
    }

    /// Draws the picker from the cookbook held: the whole screen when it `opens`, else what
    /// differs. Sets when it next changes by itself.
    fn draw_picker(
        &mut self,
        runner: &mut Runner<ui::App, Device>,
        opens: bool,
        now: Option<UtcMillis>,
    ) {
        let t = Instant::now();
        let state = self.held.state();
        let zone = state.as_ref().map_or(UTC, |s| s.context.tz);
        let at = now.map_or(UtcSeconds(0), UtcMillis::seconds);
        let seen = Seen {
            state: state.as_ref(),
            now,
            ..Seen::default()
        };
        let text = dashboard::clock_text(&seen, &mut self.widest);
        let book = cookbook(&self.book[..self.book_len]);
        let look = self.cook.look(book.as_ref(), &zone, at, fonts::strings());
        // The next minute in the frame, or the plan's day, whichever is first.
        self.page_due = now.map(|_| {
            let day = ui::picker::changes_at(book.as_ref(), &zone, at);
            day.map_or(at.next_minute(), |d| d.min(at.next_minute()))
        });
        self.page_looked = now.map(UtcMillis::seconds);
        self.opens = [None; LIST_ROWS];
        for (slot, row) in self
            .opens
            .iter_mut()
            .zip(look.iter().flat_map(|l| l.rows()))
        {
            *slot = ui::cook::list_of(&row);
        }
        self.on_panel = true;
        let (frame, waiting) = (*self.cook.frame(), self.cook.waiting());
        let picker = &mut self.picker;
        let draw = |app: &ui::App| {
            if opens {
                app.set_view(View::Picker);
            }
            ui::cooking_frame::show_clock(app, &text);
            frame.apply(app, fonts::strings(), waiting);
            picker.apply(app, look.as_ref());
        };
        if opens {
            runner.controller().refresh_temperature();
            if crate::CLEAR_GHOST {
                runner.redraw_clearing(draw);
            } else {
                runner.redraw(draw);
            }
        } else {
            runner.change(draw);
        }
        log::debug!(
            "picker {}: render {} ms",
            if opens { "opened" } else { "changed" },
            t.elapsed().as_millis()
        );
    }

    /// How long the loop may wait with nothing to do: the earliest of the dashboard's next
    /// change by itself (while no page is open), the open page's change and idle close, the
    /// asks' time limits, and the cache's next sector. A change that is due waits no time, and
    /// with none due the wait ends only with a wake. It is never longer than `IDLE`.
    pub fn wait(&self) -> Duration {
        let now = clock::now();
        let open = self.cook.open();
        let dashboard = match (self.due, now) {
            (Some(due), Some(now)) if !open => dashboard::wait_until(due, now),
            _ => IDLE,
        };
        let change = match (self.page_due, now) {
            (Some(due), Some(now)) if open => Some(dashboard::wait_until(due, now)),
            _ => None,
        };
        let writing = self.book_dirty || self.store.as_ref().is_some_and(Store::writing);
        let waits = self.cook.waits(change, self.time(), writing);
        let cook = waits.soonest().map_or(IDLE, |(_, wait)| wait);
        dashboard.min(cook).min(IDLE)
    }
}

/// UTC, for a picker with no state to say the house's zone.
const UTC: TimeZone = TimeZone {
    offset_s: 0,
    next: None,
};

/// Reads the cache's cookbook into `book`, once at start (before any message arrives, so
/// `scratch` is free); its length, or 0 when there is none.
/// It is read into `scratch` (made at start) and copied only when it decodes, so a cookbook
/// that fails its check leaves `book` as it was.
fn load_cookbook(store: Option<&mut Store>, scratch: &mut Bulk, book: &mut [u8]) -> usize {
    let Some(store) = store else {
        return 0;
    };
    scratch.bytes.resize(BULK_BYTES, 0);
    let len = store
        .read_cookbook(&mut scratch.bytes)
        .filter(|&len| cookbook(&scratch.bytes[..len]).is_some());
    if let Some(len) = len {
        book[..len].copy_from_slice(&scratch.bytes[..len]);
    }
    scratch.bytes.clear();
    len.unwrap_or(0)
}

/// The cookbook in `frame`, read in place; none when it holds no cookbook.
fn cookbook(frame: &[u8]) -> Option<Cookbook<'_>> {
    match decode::<ToDevice>(frame) {
        Ok(Read::Message(ToDevice::Cookbook(book))) => Some(book),
        _ => None,
    }
}

/// Hands the app's cooking taps to `asked`, for the next `poll`.
fn connect(app: &ui::App, asked: &Rc<Cell<Option<Ask>>>) {
    let ask = |what: Ask| {
        let asked = Rc::clone(asked);
        move || asked.set(Some(what))
    };
    app.global::<Cooking>().on_tapped(ask(Ask::Cook));
    let picker = app.global::<Picker>();
    picker.on_closed(ask(Ask::Close));
    picker.on_went_back(ask(Ask::Back));
    picker.on_previous(ask(Ask::Previous));
    picker.on_next(ask(Ask::Next));
    let planned = ask(Ask::Planned);
    picker.on_planned(move |_| planned());
    let asked = Rc::clone(asked);
    picker.on_picked(move |i| {
        if let Ok(i) = usize::try_from(i) {
            asked.set(Some(Ask::Picked(i)));
        }
    });
}

/// The first number the asks carry, from the hardware RNG, so an answer from before a restart
/// matches nothing.
fn fresh_seq() -> u16 {
    // SAFETY: `esp_random` has no preconditions.
    (unsafe { esp_idf_svc::sys::esp_random() } & 0xffff) as u16
}

/// A wait that ends only with a wake. An hour, for `pthread_cond_timedwait` counts the wait
/// in milliseconds of a 32-bit `long` (24 days at most) and a larger one wraps and returns at once.
const IDLE: Duration = Duration::from_secs(3600);

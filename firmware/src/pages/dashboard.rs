//! The production build's pages: the dashboard, which `Live` fills from the add-on and the
//! clock. `pages/gallery.rs` has the same interface.
//!
//! The loop wakes for a touch, a post from the link thread (`io::Handle`), a bare wake from it
//! (the clock was set) and the dashboard's next change by itself (`Live::wait`): the earliest
//! of the minute's end, if a clock is drawn, and the times its calendars and weather give.
//!
//! While the battery is low and unplugged (`Io::low_battery`) the empty-battery screen replaces
//! the dashboard and holds still: `Live` takes the add-on's posts but draws nothing and waits for
//! nothing of the clock, until the battery is no longer low and the dashboard is drawn again.
//!
//! A tap on a calendar widget opens its page over the dashboard. While it is open the loop wakes
//! for the earlier of the page's next change by itself and its idle close, and the dashboard
//! draws nothing; closing draws the dashboard again, whole.
//!
//! A tap on the Cook button requests the cookbook (`net::request`) and the button waits, shown
//! pressed. The loop wakes when the request ends, by its response or for want of time: the
//! cookbook page opens if the cookbook came, and if not the actions widget says so. A row of
//! the cookbook page requests its recipe the same way, and the page's frame says so if it
//! did not come.
//!
//! A tap on the to-do list's pager turns its page: the list is drawn again, and nothing is sent.
//! A tap on one of its items requests the item done, or open again, and its row waits, shown
//! pressed, until the request ends. The item changes with the state the add-on sends.

use std::time::{Duration, Instant};

use protocol::{Date, UtcMillis, UtcSeconds};
use render::{Cleanup, Event, Runner};
use ui::View;
use ui::battery_empty::{self, Hold, Turn};
use ui::calendar_widget::Shown as Calendars;
use ui::clock::Widest;
use ui::dashboard::{self, ClockText, Seen};
use ui::navigation::{Draw, Navigation};
use ui::slots::Layout;
use ui::todo_widget::Shown as Todos;
use ui::weather_widget::Shown;

use crate::clock;
use crate::device::Device;
use crate::flash_cache::Store;
use crate::fonts;
use crate::io::Io;
use crate::live::{RESPONSE_DATA_BYTES, Update};
use crate::net;
use crate::ota;
use crate::sleep;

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

/// Runs after the page turned and was drawn.
pub fn turned(_: Page) {}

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
    todos: Todos,
    /// The actions widget's switch that waits for its request.
    switches: ui::actions_widget::Shown,
    thermostat: ui::thermostat_widget::Shown,
    /// The timers widget's rows, the ones on the panel.
    timers: ui::timers_widget::Shown,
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
    /// Whether the empty-battery screen shows.
    hold: Hold,
    /// When the dashboard next changes by itself, as of the last look (`next_change`). None
    /// before a state and a clock reading, and when no widget changes with time alone.
    due: Option<UtcSeconds>,
    /// The instant of the last look, by the clock.
    looked: Option<UtcSeconds>,
    /// The local day of the last cleanup, or of the first look.
    cleaned: Option<Date>,
    /// The page open over the dashboard.
    navigation: Navigation,
    /// The showcase's picture.
    showcase: ui::showcase_widget::Shown,
    /// The flash cache the cooking pages and the picture open from, if it opened.
    store: Option<Store>,
    /// What the Cook button on the panel shows.
    cook: ui::cooking::View,
    /// Whether the weather widget showed pressed, waiting for its page.
    opening: bool,
    /// When the toast that is up comes down.
    toast_until: Option<Instant>,
}

impl Live {
    pub fn new(runner: &mut Runner<ui::App, Device>) -> Live {
        let widest = Widest::new(runner.next().measure_clock_digits());
        let weather = Shown::new();
        let calendars = Calendars::new(runner.next(), fonts::strings());
        let todos = Todos::new(runner.next(), fonts::strings());
        let switches = ui::actions_widget::Shown::new(runner.next());
        let thermostat = ui::thermostat_widget::Shown::new(runner.next());
        let navigation = Navigation::new(runner.next(), RESPONSE_DATA_BYTES);
        let timers = ui::timers_widget::Shown::new(runner.next());
        Live {
            held: Update::new(),
            stated: false,
            spare: Update::new(),
            widest,
            weather,
            calendars,
            todos,
            switches,
            thermostat,
            timers,
            drawn: ClockText::default(),
            layout: Layout::FRESH,
            offline: false,
            updating: false,
            battery: None,
            hold: Hold::new(),
            due: None,
            looked: None,
            cleaned: None,
            navigation,
            showcase: ui::showcase_widget::Shown::new(),
            store: Store::open(),
            cook: ui::cooking::View::default(),
            opening: false,
            toast_until: None,
        }
    }

    /// Runs for each event the runner hands over, before the page turns for it: a touch, so
    /// the open page, if any, is not idle, and a swipe is that page's.
    pub fn event(&mut self, _: Page, event: Event) {
        self.navigation.touched(Instant::now());
        if let Event::Swipe(direction, start) = event {
            self.navigation.swiped(direction, start);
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
        // Read after the take: a post that ends the mark has cleared it already.
        let offline = io.offline();
        let updating = io.updating();
        let battery = io.mark();
        // Before any return: a tap this poll does not serve is not kept for a later one.
        let mut turned = self.todos.asked()
            | self.timers.asked()
            | self.switches.asked()
            | self.thermostat.asked();
        let state = self.held.state();
        let seen = Seen {
            state: state.as_ref(),
            now,
            offline,
            updating,
            battery,
        };
        let at = Instant::now();
        if self.toast_until.is_some_and(|until| at >= until) {
            self.toast_until = None;
            runner.change(ui::toast::hide);
        }
        let turn = self
            .hold
            .look(io.low_battery(), &seen, fonts::strings(), at);
        // The dashboard is to be drawn whole: another screen was over it.
        let mut restoring = match turn {
            Turn::Enter => {
                log::info!("battery empty: screen on");
                // It replaces an open page too, and the dashboard comes back.
                self.navigation.close();
                runner.controller().refresh_temperature();
                let since = self.hold.since();
                self.toast_until = None;
                runner.redraw(|app| {
                    ui::toast::hide(app);
                    battery_empty::show(app, fonts::strings(), since);
                });
                return;
            }
            Turn::Since => {
                log::debug!("battery empty: time known");
                let since = self.hold.since().unwrap_or_default();
                runner.change(|app| battery_empty::show_since(app, since));
                return;
            }
            Turn::Leave => {
                log::info!("battery empty: screen off");
                true
            }
            Turn::Restart => sleep::leave(),
            Turn::Same if self.hold.showing() => {
                // A pending app keeps the radio and controller on until confirmed: without
                // contact the watcher rolls it back.
                let confirmed = !ota::awaits_confirmation();
                if self.hold.settled(confirmed && runner.settled()) {
                    sleep::enter(runner);
                }
                return;
            }
            Turn::Same => false,
        };
        if let Some(ended) = net::take_ended() {
            log::info!("request {:?} ended: {:?}", ended.kind, ended.result);
            let done = ended.result == Some(protocol::RequestResult::Done);
            turned |= self.todos.ended(ended.kind)
                | self.switches.ended(ended.kind)
                | self.thermostat.ended(ended.kind, done)
                | self.timers.ended(ended.kind)
                | self.showcase.ended(ended.kind);
            self.navigation
                .ended(ended.kind, |into| io.take_response_data(into));
            if let Some(words) = ui::toast::words(ended.kind, ended.result) {
                runner.change(|app| ui::toast::show(app, fonts::strings(), &words));
                self.toast_until = Some(at + ui::toast::SHOWN_FOR);
            }
        }
        let draw = self.navigation.step(
            state.as_ref(),
            now.map(UtcMillis::seconds),
            at,
            fonts::strings(),
            posted,
            &mut Copies(&mut self.store),
        );
        // An open page holds what a restart would lose.
        io.set_in_use(!matches!(draw, Draw::Dashboard | Draw::Closed));
        let cook = self.navigation.cooking();
        // A cooking page has the timers in its side column, whatever the layout.
        let rows = cook.shown.is_some()
            && self
                .timers
                .update(&seen, true, fonts::strings(), &mut net::request);
        // And a recipe's page its photo, or none: asked for once the recipe's own request has
        // ended, for that one is made first.
        let photo = cook.shown.is_some() && {
            let wanted = self
                .navigation
                .photo()
                .map(|id| (id, ui::showcase_widget::Place::Recipe));
            let store = &mut self.store;
            let load = |key, into: &mut Vec<u8>| {
                if let Some(store) = store {
                    store.load(key, into);
                }
            };
            self.showcase.update(wanted, false, load, &mut net::request)
        };
        match draw {
            Draw::Dashboard => {}
            Draw::Closed => {
                log::debug!("page: closed");
                restoring = true;
            }
            Draw::Same if rows || photo => {
                let (timers, showcase) = (&mut self.timers, &mut self.showcase);
                let t = Instant::now();
                runner.change(|app| {
                    timers.apply(app);
                    showcase.apply(app);
                });
                log::debug!("page: side render {} ms", t.elapsed().as_millis());
                return;
            }
            Draw::Same => return,
            Draw::Opened | Draw::Changed => {
                let (navigation, timers) = (&mut self.navigation, &mut self.timers);
                let showcase = &mut self.showcase;
                let t = Instant::now();
                runner.controller().refresh_temperature();
                let clock = dashboard::clock_text(&seen, &mut self.widest);
                let show = |app: &ui::App| {
                    navigation.show(app, fonts::strings(), &clock);
                    timers.apply(app);
                    showcase.apply(app);
                };
                if draw == Draw::Opened {
                    // Once per open: a widget's page shows what is held now, and a changed
                    // state redraws it. A cooking page shows none of the state.
                    if cook.shown.is_none() {
                        net::ask_refresh();
                    }
                    crate::redraw(runner, show);
                } else {
                    runner.change(show);
                }
                log::debug!("page: render {} ms", t.elapsed().as_millis());
                return;
            }
        }
        let marked =
            offline != self.offline || updating != self.updating || battery != self.battery;
        let timed = self.stated
            && dashboard::needs_draw(self.due, self.looked, now.map(UtcMillis::seconds));
        let opening = self.navigation.weather_waiting();
        let cooked = cook != self.cook || opening != self.opening;
        if !posted && !timed && !marked && !cooked && !turned && !restoring {
            return;
        }
        let layout = Layout::of(state.as_ref());
        let text = dashboard::clock_text_on(&seen, &layout, &mut self.widest);
        // What the time alone changes is what the widgets on the layout say of themselves: the
        // clock's digits and labels on the minute, the weather's days at a local midnight or a
        // change of offset, its reading at the minute its times are rounded to, a calendar's
        // lines at local hour boundaries, at midnight and when it goes stale, and a to-do
        // item's date at the midnight that makes it overdue. With no state the time changes
        // nothing, and the loop waits for a wake.
        self.due = dashboard::next_change(&seen, &layout, &self.calendars);
        self.looked = now.map(UtcMillis::seconds);
        // `show` gives the app what this keeps.
        let weather = self.weather.update(dashboard::weather_view(&seen).as_ref());
        let relaid = layout != self.layout;
        let calendar = self
            .calendars
            .update(&seen, &layout, &|text| runner.next().body_width(text));
        let todo = self.todos.update(
            &seen,
            &|title, due| runner.next().todo_lines(title, due),
            &mut net::request,
        );
        let switched = self.switches.update(&mut net::request);
        let unit = state
            .as_ref()
            .and_then(|s| s.locale.as_ref())
            .map(|l| l.temperature_scale)
            .unwrap_or_default();
        let card = state.as_ref().and_then(ui::slots::thermostat);
        let dialed = self
            .thermostat
            .update(card.as_ref(), unit, &mut net::request);
        let timers = self.timers.update(
            &seen,
            layout.has_timers(),
            fonts::strings(),
            &mut net::request,
        );
        let store = &mut self.store;
        let picture = self.showcase.update(
            ui::showcase_widget::showcase(state.as_ref()),
            posted,
            |key, into| {
                if let Some(store) = store {
                    store.load(key, into);
                }
            },
            &mut net::request,
        );
        if text == self.drawn
            && !marked
            && !cooked
            && !weather
            && !relaid
            && !calendar
            && !todo
            && !switched
            && !dialed
            && !timers
            && !picture
            && !restoring
        {
            if posted {
                log::debug!("state: unchanged");
            }
            return;
        }
        let changed = text != self.drawn;
        // A new local day, by the clock alone: the labels come and go with the add-on.
        let today = dashboard::local_date(&seen);
        // A whole-screen draw after the empty screen cleans what a cleanup would.
        let midnight = !restoring && today.is_some_and(|d| dashboard::cleanup_due(d, self.cleaned));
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
        self.cook = cook;
        self.opening = opening;
        let device = runner.controller();
        device.refresh_temperature();
        let (widest, shown, calendars) = (&mut self.widest, &mut self.weather, &mut self.calendars);
        let (todos, switches) = (&mut self.todos, &self.switches);
        let thermostat = &mut self.thermostat;
        let rows = &mut self.timers;
        let showcase = &mut self.showcase;
        let t = Instant::now();
        let draw = |app: &ui::App| {
            if restoring {
                app.set_view(View::Dashboard);
            }
            dashboard::show(app, &seen, widest, shown, calendars);
            todos.apply(app);
            switches.apply(app);
            thermostat.apply(app);
            rows.apply(app);
            showcase.apply(app);
            ui::cooking_frame::show(app, fonts::strings(), &cook);
            ui::weather_widget::show_opening(app, opening);
        };
        if restoring {
            crate::redraw(runner, draw);
        } else {
            runner.change(draw);
        }
        let ms = t.elapsed().as_millis();
        // One render serves every cause, and each says so: a state that clears the mark and a
        // tick that coincides with it show up as separate lines.
        if restoring {
            log::debug!("dashboard: render {ms} ms, whole");
        } else if posted {
            log::debug!("state update: render {ms} ms");
        } else if changed {
            log::debug!("time {}: render {ms} ms", self.drawn.time);
        } else if weather {
            log::debug!("weather: render {ms} ms");
        } else if calendar {
            log::debug!("calendar: render {ms} ms");
        } else if todo {
            log::debug!("to-do list: render {ms} ms");
        } else if timers {
            log::debug!("timers: render {ms} ms");
        } else if picture {
            log::debug!("picture: render {ms} ms");
        }
        if marked {
            log::debug!("status marks: render {ms} ms");
        }
        if cooked {
            log::debug!("cook button: render {ms} ms");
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

    /// Does a sector of the flash cache's work, if it has any, and says whether it did.
    pub fn keep(&mut self) -> bool {
        let picture = ui::showcase_widget::held();
        let held = self.navigation.held().chain(picture.frame());
        self.store.as_mut().is_some_and(|store| store.keep(held))
    }

    /// Whether a page turn may be drawn. The dashboard has no other page.
    pub fn draws(&self) -> bool {
        true
    }

    /// How long the loop may wait with nothing to do: until the dashboard next changes by
    /// itself, by the clock as it is now, and while the empty-battery screen shows, until a
    /// wake. A change that is due waits no time, and with none due the wait ends only with a
    /// wake. It is never longer than `IDLE`. While a page is open, the earlier of its next
    /// change and its idle close, and on a cooking page the timers' next change too. A request
    /// that has not ended ends the wait when it times out.
    pub fn wait(&self) -> Duration {
        // The screen's refresh is waited for, so that the controller goes off once it is done.
        if self.hold.settling() {
            return SETTLE_LOOK;
        }
        if self.hold.showing() {
            return IDLE;
        }
        let (now, at) = (clock::now(), Instant::now());
        let wait = match (self.navigation.wait(now, at), self.due, now) {
            (Some(wait), _, _) => wait,
            (None, Some(due), Some(now)) => dashboard::wait_until(due, now),
            _ => IDLE,
        };
        let state = self.held.state();
        let timers = self.navigation.cooking().shown.and(state.as_ref()).zip(now);
        let timers = timers.and_then(|(state, now)| {
            let due = ui::timers::changes_at(state.timers, now.seconds(), true);
            // An instant at or before `now` has already happened.
            let due = due.filter(|due| *due > now.seconds());
            due.map(|due| dashboard::wait_until(due, now))
        });
        let wait = timers.map_or(wait, |timers| timers.min(wait));
        let ends = [net::request_expires_at(), self.toast_until];
        let ends = ends.into_iter().flatten().min();
        let ends = ends.map(|ends| ends.saturating_duration_since(at));
        ends.map_or(wait, |ends| ends.min(wait)).min(IDLE)
    }
}

/// The cooking pages' copies: from the cache, if it opened, and by request of the add-on.
struct Copies<'a>(&'a mut Option<Store>);

impl ui::cooking::Source for Copies<'_> {
    fn load(&mut self, page: ui::cooking::Page, into: &mut Vec<u8>) {
        if let Some(store) = self.0 {
            store.load(page.key(), into);
        }
    }

    fn request(&mut self, kind: protocol::RequestKind) -> bool {
        net::request(kind)
    }
}

/// How often the loop looks for the empty-battery screen's refresh to have finished.
const SETTLE_LOOK: Duration = Duration::from_millis(100);

/// A wait that ends only with a wake. An hour, for `pthread_cond_timedwait` counts the wait
/// in milliseconds of a 32-bit `long` (24 days at most) and a larger one wraps and returns at once.
const IDLE: Duration = Duration::from_secs(3600);

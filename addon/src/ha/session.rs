//! The conversation with Home Assistant, with no socket in it: text in, text and events out.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use jiff::Timestamp;
use jiff::tz::TimeZone;
use protocol::{Secret, TemperatureScale, UtcMillis};
use serde_json::{Value, json};

use super::Place;
use super::calendar::{self, Window};
use super::states::{self, EntityId};

/// How long a command, or the sign-in, may go unanswered.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(30);
/// How often a ping goes out.
pub const PING_EVERY: Duration = Duration::from_secs(30);
const PINGS_UNANSWERED: usize = 2;
/// The wait before a refused forecast subscription is tried again; each refusal doubles it.
pub const FORECAST_RETRY_FIRST: Duration = Duration::from_secs(30);
pub const FORECAST_RETRY_LAST: Duration = Duration::from_secs(600);
/// How long a forecast subscription may go without an event before it is made again.
///
/// Home Assistant sends nothing when the entity is removed or reloaded: the subscription just
/// stops. Integrations push about hourly at the slowest, so three hours of silence is a dead
/// subscription; a needless resubscribe costs one message and returns the current forecast.
pub const FORECAST_SILENT_FOR: Duration = Duration::from_secs(3 * 3600);
/// How often the weather entity's last report is read. Home Assistant's `state_reported`
/// event cannot be subscribed to, so the add-on asks. Integrations report about hourly, so by
/// this stamp a reading is at most about an hour and a half old while the integration reports.
/// Each read is a template subscription that lasts for one rendered value.
pub const REPORTED_POLL_EVERY: Duration = Duration::from_secs(30 * 60);
/// The wait before a refused calendar subscription is tried again; each refusal doubles it.
pub const CALENDAR_RETRY_FIRST: Duration = Duration::from_secs(30);
pub const CALENDAR_RETRY_LAST: Duration = Duration::from_secs(600);
/// How long a calendar subscription may go without an event before it is made again.
///
/// A starting value: integrations write a calendar's state at least this often on a day with
/// events, so an hour of silence is taken as a dead subscription. A needless resubscribe costs
/// one message and returns the same list.
pub const CALENDAR_SILENT_FOR: Duration = Duration::from_secs(3600);
/// The least time between two updates asked of the calendars' sources: an update is a request
/// to each calendar's provider.
pub const CALENDAR_REFRESH_EVERY: Duration = Duration::from_secs(60);
/// Added to the wait for a local midnight, so that a wall clock that slews cannot wake the
/// session just before it.
const MIDNIGHT_MARGIN: Duration = Duration::from_secs(1);

/// Why the conversation ends.
#[derive(Debug, PartialEq)]
pub enum Fail {
    /// Home Assistant refused the token: retrying cannot help.
    Refused,
    /// Anything else; the connection is closed and tried again.
    Broken(String),
}

#[derive(Debug, PartialEq)]
pub enum Event {
    SignedIn,
    /// The end of the request with this id (see `Session::request`): its `result`, or the
    /// error code of a refusal.
    Answered {
        id: u64,
        outcome: Result<Value, String>,
    },
    /// The config's time zone, its language as a BCP-47 tag when it names one, its unit
    /// system's temperature scale, and its place when it has one.
    Config {
        time_zone: String,
        language: Option<String>,
        temperature_scale: TemperatureScale,
        place: Option<Place>,
    },
    /// The `event` of a `subscribe_entities` message.
    Entities(Value),
    /// A read of the time the weather entity's integration last reported is over: the time a
    /// template rendered, or `None` when the read was refused, failed or gave no time.
    Reported(Option<UtcMillis>),
    /// The `forecast` of a forecast event: a list, or `null` when there is none.
    Forecast(Value),
    /// Home Assistant refused the forecast subscription, with its error code. The connection
    /// stays up and the subscription is tried again later: the entity may not exist yet.
    ForecastRefused(String),
    /// As `Forecast` and `ForecastRefused`, for the hourly forecast.
    Hours(Value),
    HoursRefused(String),
    /// The `items` of a to-do list event: the whole list.
    Todo(Value),
    /// Home Assistant refused the to-do list subscription, with its error code. The connection
    /// stays up and the subscription is tried again later: the list may not be loaded yet.
    TodoRefused(String),
    /// An event of a calendar subscription: the `events` of the event, `None` when it has none.
    Calendar {
        entity: String,
        events: Option<Value>,
    },
    /// Home Assistant refused a calendar subscription, with its error code. The connection stays
    /// up and the subscription is tried again later.
    CalendarRefused {
        entity: String,
        code: String,
    },
    /// The config's zone cannot be read and no zone has been set: no calendar can be
    /// subscribed, so every followed calendar is failed.
    CalendarsWithoutZone,
    /// Every calendar is asked again, for the window that starts at this time: the answers held
    /// are for another window.
    CalendarsAsked(String),
}

/// What to do after a message or a tick.
#[derive(Debug, Default, PartialEq)]
pub struct Step {
    pub send: Vec<String>,
    pub events: Vec<Event>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Config,
    Subscribe,
    Entities,
    /// The template subscription that renders the weather entity's last report.
    Template,
    /// The forecast subscription at this index.
    Forecast(usize),
    Todo,
    /// The subscription of the calendar at this index.
    Calendar(usize),
    Unsubscribe,
    /// The service call that updates the calendars. Its answer comes once their sources have
    /// been read, so it is not held to `ANSWER_WITHIN`.
    Update,
    Ping,
    /// A request that returns its answer. It is not held to `ANSWER_WITHIN`: its caller has a
    /// limit of its own, and Home Assistant may be waiting on a slow integration.
    Call,
}

enum Stage {
    AwaitRequired,
    AwaitOk,
    SignedIn,
}

pub struct Session<'a> {
    token: &'a Secret,
    wanted: &'a [EntityId],
    /// The `subscribe_entities` command's id, which its events carry.
    entities: Option<u64>,
    /// The weather entity whose last report is read.
    reporter: Option<&'a str>,
    /// The forecasts subscribed to.
    forecasts: Vec<(Span, Lane<'a>)>,
    /// The first wait before a refused forecast subscription is tried again.
    forecast_retry_first: Duration,
    /// The to-do list entity to subscribe to, and the command's id.
    todo: Option<&'a str>,
    todo_id: Option<u64>,
    /// When a refused to-do subscription is sent again.
    todo_retry_at: Option<Instant>,
    /// The entity is gone, or was refused: its next state is a reason to subscribe again.
    todo_gone: bool,
    /// When the weather entity's last report is read next, and how often.
    reported_at: Option<Instant>,
    reported_every: Duration,
    /// The template subscription that has not given its value yet, and its command's id.
    reported_id: Option<u64>,
    calendars: Calendars<'a>,
    stage: Stage,
    next_id: u64,
    pending: HashMap<u64, (Kind, Instant)>,
    sign_in_by: Instant,
    ping_at: Instant,
}

/// The calendar subscriptions: one lane for each entity followed.
struct Calendars<'a> {
    lanes: Vec<Lane<'a>>,
    /// The clock the windows are cut from.
    wall: Option<&'a (dyn Fn() -> Timestamp + Sync)>,
    /// The first wait before a refused subscription is tried again.
    retry_first: Duration,
    /// The home's zone, by name and as rules, once the config has given it.
    zone: Option<(String, TimeZone)>,
    /// When the windows are out of date, and every subscription is made again.
    moves_at: Option<Instant>,
    /// When the calendars were last asked to update.
    refreshed: Option<Instant>,
    /// Whether an unreadable zone has been warned of since a readable one last came.
    zone_warned: bool,
}

impl Default for Calendars<'_> {
    fn default() -> Self {
        Self {
            lanes: Vec::new(),
            wall: None,
            retry_first: CALENDAR_RETRY_FIRST,
            zone: None,
            moves_at: None,
            refreshed: None,
            zone_warned: false,
        }
    }
}

impl<'a> Calendars<'a> {
    /// The window of the home's day now; none before the zone is known.
    fn window(&self) -> Option<Window> {
        let (_, zone) = self.zone.as_ref()?;
        calendar::window(zone, self.wall?())
    }

    /// The lane whose subscription has this command id.
    fn lane_of(&mut self, id: Option<u64>) -> Option<&mut Lane<'a>> {
        let id = id?;
        self.lanes.iter_mut().find(|lane| lane.id == Some(id))
    }
}

/// The kinds of forecast subscribed to.
#[derive(Clone, Copy)]
enum Span {
    /// What NWS gives: day and night periods.
    TwiceDaily,
    Hourly,
}

impl Span {
    fn word(self) -> &'static str {
        match self {
            Span::TwiceDaily => "twice_daily",
            Span::Hourly => "hourly",
        }
    }

    fn arrived(self, items: Value) -> Event {
        match self {
            Span::TwiceDaily => Event::Forecast(items),
            Span::Hourly => Event::Hours(items),
        }
    }

    fn refused(self, code: String) -> Event {
        match self {
            Span::TwiceDaily => Event::ForecastRefused(code),
            Span::Hourly => Event::HoursRefused(code),
        }
    }
}

/// One entity's subscription, to its calendar or to a forecast.
struct Lane<'a> {
    entity: &'a str,
    /// The subscription command's id, which its events carry; none while it is not asked for.
    id: Option<u64>,
    /// When a refused subscription is sent again, and the wait after that one.
    retry_at: Option<Instant>,
    retry: Duration,
    /// When the subscription counts as silent: set once it is accepted, moved by every event.
    silent_at: Option<Instant>,
}

impl<'a> Lane<'a> {
    fn new(entity: &'a str, retry: Duration) -> Self {
        Self {
            entity,
            id: None,
            retry_at: None,
            retry,
            silent_at: None,
        }
    }

    /// The times this lane next has something to do.
    fn due(&self) -> [Option<Instant>; 2] {
        [self.retry_at, self.silent_at]
    }
}

fn broken<T>(why: &str) -> Result<T, Fail> {
    Err(Fail::Broken(why.into()))
}

impl<'a> Session<'a> {
    pub fn new(token: &'a Secret, wanted: &'a [EntityId], now: Instant) -> Self {
        Self {
            token,
            wanted,
            entities: None,
            reporter: None,
            forecasts: Vec::new(),
            forecast_retry_first: FORECAST_RETRY_FIRST,
            todo: None,
            todo_id: None,
            todo_retry_at: None,
            todo_gone: false,
            reported_at: None,
            reported_every: REPORTED_POLL_EVERY,
            reported_id: None,
            calendars: Calendars::default(),
            stage: Stage::AwaitRequired,
            next_id: 1,
            pending: HashMap::new(),
            sign_in_by: now + ANSWER_WITHIN,
            ping_at: now + PING_EVERY,
        }
    }

    /// Also subscribes to the twice-daily forecast of a weather entity, and reads when its
    /// integration last reported.
    pub fn with_forecast(mut self, entity: &'a str) -> Self {
        self.reporter = Some(entity);
        self.with_span(Span::TwiceDaily, entity)
    }

    /// Also subscribes to the hourly forecast of a weather entity.
    pub fn with_hours(self, entity: &'a str) -> Self {
        self.with_span(Span::Hourly, entity)
    }

    fn with_span(mut self, span: Span, entity: &'a str) -> Self {
        let lane = Lane::new(entity, self.forecast_retry_first);
        self.forecasts.push((span, lane));
        self
    }

    /// Sets the first wait before a refused forecast subscription is sent again.
    pub fn with_forecast_retry(mut self, first: Duration) -> Self {
        self.forecast_retry_first = first;
        for (_, lane) in &mut self.forecasts {
            lane.retry = first;
        }
        self
    }

    /// Also subscribes to the items of a to-do list entity, which must be one of the entities
    /// whose states are followed: its state says when to subscribe again.
    pub fn with_todo(mut self, entity: &'a str) -> Self {
        self.todo = Some(entity);
        self
    }

    /// Sets how often the weather entity's last report is read.
    pub fn with_reported_poll(mut self, every: Duration) -> Self {
        self.reported_every = every;
        self
    }

    /// Also subscribes to the events of calendar entities, each once however often it is named.
    /// `wall` is the clock the windows are cut from; the session's other times are monotonic.
    pub fn with_calendars(
        mut self,
        entities: &'a [EntityId],
        wall: &'a (dyn Fn() -> Timestamp + Sync),
    ) -> Self {
        self.calendars.lanes = calendar::distinct(entities)
            .into_iter()
            .map(|entity| Lane::new(entity, self.calendars.retry_first))
            .collect();
        self.calendars.wall = Some(wall);
        self
    }

    /// Sets the first wait before a refused calendar subscription is sent again.
    pub fn with_calendar_retry(mut self, first: Duration) -> Self {
        self.calendars.retry_first = first;
        for lane in &mut self.calendars.lanes {
            lane.retry = first;
        }
        self
    }

    /// When `tick` next has something to do.
    pub fn deadline(&self) -> Instant {
        if !matches!(self.stage, Stage::SignedIn) {
            return self.sign_in_by;
        }
        let late = self
            .pending
            .values()
            .filter(|(kind, _)| !matches!(kind, Kind::Ping | Kind::Update | Kind::Call))
            .map(|(_, sent)| *sent + ANSWER_WITHIN)
            .min();
        [
            late,
            Some(self.ping_at),
            self.todo_retry_at,
            self.reported_at,
            self.calendars.moves_at,
        ]
        .into_iter()
        .chain(self.forecasts.iter().flat_map(|(_, lane)| lane.due()))
        .chain(self.calendars.lanes.iter().flat_map(Lane::due))
        .flatten()
        .min()
        .unwrap_or(self.ping_at)
    }

    /// Acts on the clock: fails a late command, sends a due ping.
    pub fn tick(&mut self, now: Instant) -> Result<Step, Fail> {
        let mut step = Step::default();
        if now < self.deadline() {
            return Ok(step);
        }
        if !matches!(self.stage, Stage::SignedIn) {
            return broken("sign-in timed out");
        }
        if self.pending.values().any(|(kind, sent)| {
            !matches!(kind, Kind::Ping | Kind::Update | Kind::Call) && now >= *sent + ANSWER_WITHIN
        }) {
            return broken("a command went unanswered for 30 s");
        }
        if now >= self.ping_at {
            let unanswered = self.pending.values().filter(|(k, _)| *k == Kind::Ping);
            if unanswered.count() >= PINGS_UNANSWERED {
                return broken("two pings went unanswered");
            }
            step.send
                .push(self.command(Kind::Ping, "ping", json!({}), now));
            self.ping_at = now + PING_EVERY;
        }
        for i in 0..self.forecasts.len() {
            let lane = &mut self.forecasts[i].1;
            if !lane.due().into_iter().flatten().any(|at| now >= at) {
                continue;
            }
            // One that has gone silent is still open; a refused one has no id.
            if let Some(id) = lane.id.take() {
                let unsubscribe = json!({ "subscription": id });
                step.send.push(self.command(
                    Kind::Unsubscribe,
                    "unsubscribe_events",
                    unsubscribe,
                    now,
                ));
            }
            self.subscribe_forecast(i, now, &mut step);
        }
        if self.todo_retry_at.is_some_and(|at| now >= at) {
            self.subscribe_todo(now, &mut step);
        }
        if self.reported_at.is_some_and(|at| now >= at) {
            self.read_reported(now, &mut step);
        }
        self.tick_calendars(now, &mut step);
        Ok(step)
    }

    /// Subscribes to a template that renders the weather entity's `last_reported`, and sets
    /// the time to do it again. The first rendered value ends the subscription (see
    /// `reported_value`); one still open from the last read is ended first.
    ///
    /// The template reads the entity's live state. `get_states` is no help: Home Assistant
    /// caches a state's JSON and, when a report changes nothing, moves `last_reported` without
    /// clearing that cache, so the answer keeps the old time. `subscribe_events` cannot give
    /// `state_reported` (Home Assistant refuses a listener on it without a filter, and that
    /// command sets none), and `subscribe_entities` leaves `last_reported` out.
    fn read_reported(&mut self, now: Instant, step: &mut Step) {
        let Some(entity) = self.reporter else { return };
        self.reported_at = Some(now + self.reported_every);
        self.end_reported(now, step);
        // A JSON string is a valid template string, whatever the entity's name holds. An
        // entity that is not there renders as nothing.
        let entity = json!(entity);
        let template = format!(
            "{{{{ states[{entity}].last_reported.isoformat() if states[{entity}] else '' }}}}"
        );
        self.reported_id = Some(self.next_id);
        let render = json!({ "template": template, "report_errors": true });
        step.send
            .push(self.command(Kind::Template, "render_template", render, now));
    }

    /// Ends the template subscription, if one is open.
    fn end_reported(&mut self, now: Instant, step: &mut Step) {
        if let Some(id) = self.reported_id.take() {
            let unsubscribe = json!({ "subscription": id });
            step.send
                .push(self.command(Kind::Unsubscribe, "unsubscribe_events", unsubscribe, now));
        }
    }

    /// Takes the first value the template subscription renders: an `event` with a `result`, or
    /// with an `error` at level `ERROR` when the template failed. Either ends the read, and the
    /// subscription. Other events, such as the warnings `report_errors` also sends, are
    /// ignored and the subscription stays open for the value. Home Assistant renders again only
    /// when the state changes, which this read has no use for.
    fn reported_value(&mut self, event: &Value, now: Instant, step: &mut Step) {
        let at = if let Some(result) = event.get("result") {
            states::reported_in(result)
        } else if event["level"] == "ERROR" && event.get("error").is_some() {
            None
        } else {
            return;
        };
        self.end_reported(now, step);
        if at.is_none() {
            log::trace!("the template rendered no last_reported for the weather entity");
        }
        step.events.push(Event::Reported(at));
    }

    /// Sends the forecast subscription at this index, and waits for its answer.
    fn subscribe_forecast(&mut self, i: usize, now: Instant, step: &mut Step) {
        let (span, lane) = &mut self.forecasts[i];
        lane.id = Some(self.next_id);
        lane.retry_at = None;
        lane.silent_at = None;
        let forecast = json!({ "entity_id": lane.entity, "forecast_type": span.word() });
        step.send.push(self.command(
            Kind::Forecast(i),
            "weather/subscribe_forecast",
            forecast,
            now,
        ));
    }

    /// Sends the to-do list subscription, ending the one that is open. Home Assistant answers
    /// with the whole list, and sends it again whenever it changes.
    fn subscribe_todo(&mut self, now: Instant, step: &mut Step) {
        let Some(entity) = self.todo else { return };
        if let Some(id) = self.todo_id {
            let unsubscribe = json!({ "subscription": id });
            step.send
                .push(self.command(Kind::Unsubscribe, "unsubscribe_events", unsubscribe, now));
        }
        self.todo_id = Some(self.next_id);
        (self.todo_retry_at, self.todo_gone) = (None, false);
        let subscribe = json!({ "entity_id": entity });
        step.send
            .push(self.command(Kind::Todo, "todo/item/subscribe", subscribe, now));
    }

    /// Subscribes to the to-do list again when its entity is back after being gone or
    /// unavailable: Home Assistant sends nothing when an integration is reloaded, and the
    /// subscription just stops.
    fn follow_todo_entity(&mut self, event: &Value, now: Instant, step: &mut Step) {
        let Some(entity) = self.todo else { return };
        let removed = event["r"]
            .as_array()
            .is_some_and(|r| r.contains(&json!(entity)));
        let state = event["a"][entity]["s"]
            .as_str()
            .or_else(|| event["c"][entity]["+"]["s"].as_str());
        match state {
            _ if removed => self.todo_gone = true,
            Some("unavailable") => self.todo_gone = true,
            Some(_) if self.todo_gone => self.subscribe_todo(now, step),
            _ => {}
        }
    }

    /// Moves the windows at the next local midnight, and sends the subscriptions that are due:
    /// a refused one whose wait is over, a silent one.
    fn tick_calendars(&mut self, now: Instant, step: &mut Step) {
        if self.calendars.moves_at.is_some_and(|at| now >= at) {
            log::info!(
                "calendars: a new day, {} subscriptions made again",
                self.calendars.lanes.len()
            );
            self.resubscribe_calendars(now, step);
            return;
        }
        let mut silent = 0;
        for i in 0..self.calendars.lanes.len() {
            let lane = &self.calendars.lanes[i];
            if lane.retry_at.is_some_and(|at| now >= at) {
                self.subscribe_calendar(i, now, step);
            } else if lane.silent_at.is_some_and(|at| now >= at) {
                silent += 1;
                self.unsubscribe_calendar(i, now, step);
                self.subscribe_calendar(i, now, step);
            }
        }
        if silent > 0 {
            log::trace!("calendars: {silent} subscriptions silent for an hour, made again");
        }
    }

    /// Ends every calendar subscription and makes it again for the window of the day it is now,
    /// and waits for the end of that day. Nothing is sent before the zone is known.
    fn resubscribe_calendars(&mut self, now: Instant, step: &mut Step) {
        let Some(window) = self.calendars.window() else {
            return;
        };
        let wall = self.calendars.wall.map_or(window.moves_at, |wall| wall());
        let until = window.moves_at.duration_since(wall);
        let wait = Duration::try_from(until).unwrap_or(Duration::ZERO);
        self.calendars.moves_at = Some(now + wait + MIDNIGHT_MARGIN);
        step.events
            .push(Event::CalendarsAsked(window.start.clone()));
        for i in 0..self.calendars.lanes.len() {
            self.unsubscribe_calendar(i, now, step);
            self.send_calendar(i, &window, now, step);
        }
    }

    pub fn signed_in(&self) -> bool {
        matches!(self.stage, Stage::SignedIn)
    }

    /// Sends the command of this `kind`, with `extra` as its other fields, and gives its id.
    /// Its answer comes as `Event::Answered`, however late. Only for a session that is signed
    /// in.
    pub fn request(&mut self, kind: &str, extra: Value, now: Instant) -> (u64, Step) {
        let id = self.next_id;
        let send = vec![self.command(Kind::Call, kind, extra, now)];
        let step = Step {
            send,
            events: Vec::new(),
        };
        (id, step)
    }

    /// Asks Home Assistant to read the subscribed calendars from their sources, at most once
    /// in `CALENDAR_REFRESH_EVERY`; the subscriptions then deliver what was read. Subscribing
    /// again would not do: Home Assistant answers a subscription from the copy it holds, which
    /// for a synced calendar is up to 15 minutes old.
    pub fn refresh_calendars(&mut self, now: Instant) -> Step {
        let mut step = Step::default();
        let lanes = self.calendars.lanes.iter();
        let subscribed: Vec<&str> = lanes.filter(|l| l.id.is_some()).map(|l| l.entity).collect();
        let last = self.calendars.refreshed;
        if subscribed.is_empty() || last.is_some_and(|at| now < at + CALENDAR_REFRESH_EVERY) {
            return step;
        }
        self.calendars.refreshed = Some(now);
        log::debug!("calendars: {} asked to update", subscribed.len());
        let update = json!({
            "domain": "homeassistant",
            "service": "update_entity",
            "service_data": { "entity_id": subscribed },
        });
        step.send
            .push(self.command(Kind::Update, "call_service", update, now));
        step
    }

    /// Sends the subscription of one calendar for today's window, and waits for its answer.
    fn subscribe_calendar(&mut self, i: usize, now: Instant, step: &mut Step) {
        if let Some(window) = self.calendars.window() {
            self.send_calendar(i, &window, now, step);
        }
    }

    fn send_calendar(&mut self, i: usize, window: &Window, now: Instant, step: &mut Step) {
        let lane = &mut self.calendars.lanes[i];
        lane.id = Some(self.next_id);
        lane.retry_at = None;
        lane.silent_at = None;
        let subscribe = json!({
            "entity_id": lane.entity,
            "start": window.start,
            "end": window.end,
        });
        step.send.push(self.command(
            Kind::Calendar(i),
            "calendar/event/subscribe",
            subscribe,
            now,
        ));
    }

    /// Ends a calendar's subscription, if it has one: its events are no longer its.
    fn unsubscribe_calendar(&mut self, i: usize, now: Instant, step: &mut Step) {
        if let Some(id) = self.calendars.lanes[i].id.take() {
            let unsubscribe = json!({ "subscription": id });
            step.send
                .push(self.command(Kind::Unsubscribe, "unsubscribe_events", unsubscribe, now));
        }
    }

    /// Follows the zone the config names: a new zone is a new window.
    fn follow_zone(&mut self, name: &str, now: Instant, step: &mut Step) {
        if self.calendars.lanes.is_empty()
            || self.calendars.zone.as_ref().is_some_and(|(n, _)| n == name)
        {
            return;
        }
        let Ok(zone) = TimeZone::get(name) else {
            // The name is not logged: it can say where the home is.
            if !std::mem::replace(&mut self.calendars.zone_warned, true) {
                log::warn!("calendars: the time zone is not in the tz database");
            } else {
                log::trace!("calendars: the time zone is again not in the tz database");
            }
            if self.calendars.zone.is_none() {
                step.events.push(Event::CalendarsWithoutZone);
            }
            return;
        };
        self.calendars.zone_warned = false;
        let changed = self.calendars.zone.replace((name.into(), zone)).is_some();
        if changed {
            log::info!(
                "calendars: the time zone changed, {} subscriptions made again",
                self.calendars.lanes.len()
            );
        }
        self.resubscribe_calendars(now, step);
    }

    fn command(&mut self, kind: Kind, name: &str, extra: Value, now: Instant) -> String {
        let id = self.next_id;
        self.next_id += 1;
        self.pending.insert(id, (kind, now));
        let mut message = json!({ "id": id, "type": name });
        if let (Some(m), Some(e)) = (message.as_object_mut(), extra.as_object()) {
            m.extend(e.clone());
        }
        message.to_string()
    }

    pub fn on_text(&mut self, text: &str, now: Instant) -> Result<Step, Fail> {
        // The parse error and the message are left out of any error: neither is ours to print.
        let Ok(mut message) = serde_json::from_str::<Value>(text) else {
            return broken("a message was not JSON");
        };
        let kind = message["type"].as_str().unwrap_or("");
        let mut step = Step::default();
        match (&self.stage, kind) {
            (Stage::AwaitRequired, "auth_required") => {
                let auth = json!({ "type": "auth", "access_token": self.token.expose() });
                step.send.push(auth.to_string());
                self.stage = Stage::AwaitOk;
            }
            (Stage::AwaitOk, "auth_ok") => {
                self.stage = Stage::SignedIn;
                self.ping_at = now + PING_EVERY;
                step.events.push(Event::SignedIn);
                step.send
                    .push(self.command(Kind::Config, "get_config", json!({}), now));
                let subscribe = json!({ "event_type": "core_config_updated" });
                step.send
                    .push(self.command(Kind::Subscribe, "subscribe_events", subscribe, now));
                // Before the entities, so that the report time is held when the state arrives.
                self.read_reported(now, &mut step);
                if !self.wanted.is_empty() {
                    self.entities = Some(self.next_id);
                    let entities = json!({ "entity_ids": self.wanted });
                    step.send.push(self.command(
                        Kind::Entities,
                        "subscribe_entities",
                        entities,
                        now,
                    ));
                }
                for i in 0..self.forecasts.len() {
                    self.subscribe_forecast(i, now, &mut step);
                }
                self.subscribe_todo(now, &mut step);
            }
            (Stage::AwaitOk, "auth_invalid") => return Err(Fail::Refused),
            (Stage::SignedIn, "result") => self.result(&mut message, now, &mut step)?,
            (Stage::SignedIn, "pong") => {
                let known = message["id"]
                    .as_u64()
                    .and_then(|id| self.pending.remove(&id));
                if known.is_none_or(|(kind, _)| kind != Kind::Ping) {
                    return broken("a pong answered nothing");
                }
            }
            (Stage::SignedIn, "event") => {
                if self.entities.is_some() && message["id"].as_u64() == self.entities {
                    self.follow_todo_entity(&message["event"], now, &mut step);
                    step.events.push(Event::Entities(message["event"].clone()));
                } else if self.todo_id.is_some() && message["id"].as_u64() == self.todo_id {
                    match message["event"].get("items") {
                        Some(items) if items.is_array() => {
                            step.events.push(Event::Todo(items.clone()));
                        }
                        _ => return broken("a to-do list event had no list of items"),
                    }
                } else if self.reported_id.is_some() && message["id"].as_u64() == self.reported_id {
                    self.reported_value(&message["event"], now, &mut step);
                } else if let Some((span, lane)) = self
                    .forecasts
                    .iter_mut()
                    .find(|(_, lane)| lane.id.is_some() && lane.id == message["id"].as_u64())
                {
                    // `null` is a forecast Home Assistant has gone without; a missing key or
                    // anything but a list is not Home Assistant's doing.
                    match message["event"].get("forecast") {
                        Some(f) if f.is_null() || f.is_array() => {
                            lane.silent_at = Some(now + FORECAST_SILENT_FOR);
                            step.events.push(span.arrived(f.clone()));
                        }
                        _ => return broken("a forecast event had no forecast list or null"),
                    }
                } else if let Some(lane) = self.calendars.lane_of(message["id"].as_u64()) {
                    lane.silent_at = Some(now + CALENDAR_SILENT_FOR);
                    step.events.push(Event::Calendar {
                        entity: lane.entity.into(),
                        events: message["event"].get("events").cloned(),
                    });
                } else if message["event"]["event_type"] == "core_config_updated" {
                    step.send
                        .push(self.command(Kind::Config, "get_config", json!({}), now));
                }
            }
            (Stage::SignedIn, _) => {}
            _ => return broken("an unexpected message during sign-in"),
        }
        Ok(step)
    }

    fn result(&mut self, message: &mut Value, now: Instant, step: &mut Step) -> Result<(), Fail> {
        let id = message["id"].as_u64();
        let Some((id, (kind, _))) = id.and_then(|id| Some((id, self.pending.remove(&id)?))) else {
            return broken("a result answered nothing");
        };
        if kind == Kind::Call {
            let outcome = if message["success"] == true {
                Ok(message["result"].take())
            } else {
                // Only the code: the message can name an entity.
                Err(error_code(&message["error"]["code"]).into())
            };
            step.events.push(Event::Answered { id, outcome });
            return Ok(());
        }
        let ended = match kind {
            Kind::Calendar(i) => self.calendars.lanes[i].id != Some(id),
            Kind::Todo => self.todo_id != Some(id),
            _ => false,
        };
        if ended {
            // The answer to a subscription that has been ended since.
            return Ok(());
        }
        if message["success"] != true {
            // Only the code: the message can name an entity.
            let code = error_code(&message["error"]["code"]);
            match kind {
                Kind::Calendar(i) => {
                    let lane = &mut self.calendars.lanes[i];
                    lane.id = None;
                    lane.retry_at = Some(now + lane.retry);
                    lane.retry = (lane.retry * 2).min(CALENDAR_RETRY_LAST);
                    step.events.push(Event::CalendarRefused {
                        entity: lane.entity.into(),
                        code: code.into(),
                    });
                    return Ok(());
                }
                Kind::Forecast(i) => {
                    let (span, lane) = &mut self.forecasts[i];
                    lane.id = None;
                    lane.retry_at = Some(now + lane.retry);
                    lane.retry = (lane.retry * 2).min(FORECAST_RETRY_LAST);
                    step.events.push(span.refused(code.into()));
                    return Ok(());
                }
                Kind::Todo => {
                    (self.todo_id, self.todo_gone) = (None, true);
                    self.todo_retry_at = Some(now + FORECAST_RETRY_FIRST);
                    step.events.push(Event::TodoRefused(code.into()));
                    return Ok(());
                }
                // The last report read stays until a newer one arrives or the connection drops;
                // the next read is in `REPORTED_POLL_EVERY`. A refusal of an earlier read,
                // ended since, is not this read's.
                Kind::Template => {
                    if self.reported_id == message["id"].as_u64() {
                        self.reported_id = None;
                        log::trace!("Home Assistant refused the template ({code})");
                        step.events.push(Event::Reported(None));
                    }
                    return Ok(());
                }
                // The subscription may be gone already, which is what was wanted.
                Kind::Unsubscribe => return Ok(()),
                // The calendars stay as Home Assistant holds them.
                Kind::Update => {
                    log::warn!("calendars: Home Assistant refused to update them ({code})");
                    return Ok(());
                }
                _ => {}
            }
            return Err(Fail::Broken(format!(
                "Home Assistant answered a command with an error ({code})"
            )));
        }
        if let Kind::Forecast(i) = kind {
            let lane = &mut self.forecasts[i].1;
            lane.retry = self.forecast_retry_first;
            lane.silent_at = Some(now + FORECAST_SILENT_FOR);
        }
        if let Kind::Calendar(i) = kind {
            let lane = &mut self.calendars.lanes[i];
            lane.retry = self.calendars.retry_first;
            lane.silent_at = Some(now + CALENDAR_SILENT_FOR);
        }
        if kind == Kind::Config {
            let Some(zone) = message["result"]["time_zone"].as_str() else {
                return broken("the config has no time_zone");
            };
            let language = message["result"]["language"].as_str().map(String::from);
            // Home Assistant's unit systems have these two and no other.
            let unit = message["result"]["unit_system"]["temperature"].as_str();
            let temperature_scale = match unit {
                Some("°F") => TemperatureScale::Fahrenheit,
                _ => TemperatureScale::Celsius,
            };
            let number = |name: &str| message["result"][name].as_f64();
            let place = number("latitude").zip(number("longitude"));
            let place = place.map(|(latitude, longitude)| Place {
                latitude,
                longitude,
                elevation: number("elevation"),
            });
            step.events.push(Event::Config {
                time_zone: zone.into(),
                language,
                temperature_scale,
                place,
            });
            self.follow_zone(zone, now, step);
        }
        Ok(())
    }
}

/// Home Assistant's error code, such as `not_found`, when it looks like one.
fn error_code(code: &Value) -> &str {
    match code.as_str() {
        Some(c) if c.len() <= 40 && c.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') => c,
        _ => "no usable code",
    }
}

/// How long to wait before the next connection: 1, 2, 4 ... 60 s.
pub struct Backoff(Duration);

impl Backoff {
    const FIRST: Duration = Duration::from_secs(1);
    const LAST: Duration = Duration::from_secs(60);

    pub fn new() -> Self {
        Self(Self::FIRST)
    }

    /// The wait now, and the longer one after it.
    pub fn wait(&mut self) -> Duration {
        let wait = self.0;
        self.0 = (wait * 2).min(Self::LAST);
        wait
    }

    pub fn reset(&mut self) {
        self.0 = Self::FIRST;
    }

    /// The wait after a connection that did, or did not, read the config.
    ///
    /// Only a read config starts the waits again: a client that signs in and
    /// fails every command must still back off.
    pub fn after(&mut self, read_config: bool) -> Duration {
        if read_config {
            self.reset();
        }
        self.wait()
    }
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new()
    }
}

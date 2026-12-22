//! The conversation with Home Assistant, with no socket in it: text in, text and events out.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use jiff::Timestamp;
use jiff::tz::TimeZone;
use protocol::{Secret, UtcMillis};
use serde_json::{Value, json};

use super::calendar::{self, Window};
use super::states::{self, EntityId};

/// How long a command, or the sign-in, may go unanswered.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(30);
/// How often a ping goes out.
pub const PING_EVERY: Duration = Duration::from_secs(30);
/// The limit given to a request whose own would overflow the clock.
pub const FAR_OFF: Duration = Duration::from_secs(10 * 365 * 24 * 3600);
/// How long the late answer of a request that timed out is still expected.
const FORGET_AFTER: Duration = Duration::from_secs(300);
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

/// Why a request that returns its answer (see `Session::request`) has none.
#[derive(Clone, Debug, PartialEq)]
pub enum CallError {
    /// Home Assistant refused it, with its error code.
    Refused(String),
    /// No answer came within the request's time limit.
    TimedOut,
    /// The connection ended first; the request may or may not have been carried out.
    Lost,
    /// The client has stopped, so the request was never sent and may be tried again.
    Closed,
    /// Home Assistant answered, but not in the shape the request expects.
    Odd,
}

#[derive(Debug, PartialEq)]
pub enum Event {
    SignedIn,
    /// The end of a request made with `Session::request`, by the `call` it was made with.
    Answered {
        call: u64,
        outcome: Result<Value, CallError>,
    },
    TimeZone(String),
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
    Forecast,
    /// The subscription of the calendar at this index.
    Calendar(usize),
    Unsubscribe,
    Ping,
    /// A request that returns its answer; its entry in `calls` holds the rest.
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
    /// The weather entity to subscribe a forecast for, and the command's id.
    forecast: Option<&'a str>,
    forecast_id: Option<u64>,
    /// When a refused forecast subscription is sent again, and the wait after that one.
    forecast_retry_at: Option<Instant>,
    forecast_retry: Duration,
    forecast_retry_first: Duration,
    /// When the subscription counts as silent: set once it is accepted, moved by every event.
    forecast_silent_at: Option<Instant>,
    /// When the weather entity's last report is read next, and how often.
    reported_at: Option<Instant>,
    reported_every: Duration,
    /// The template subscription that has not given its value yet, and its command's id.
    reported_id: Option<u64>,
    calendars: Calendars<'a>,
    stage: Stage,
    next_id: u64,
    pending: HashMap<u64, (Kind, Instant)>,
    /// The requests that return their answer: by command id, the caller's `call` and when the
    /// time limit ends.
    calls: HashMap<u64, (u64, Instant)>,
    /// The command ids of requests that timed out, and when each is forgotten; their late
    /// answers are dropped until then.
    abandoned: HashMap<u64, Instant>,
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

/// One calendar entity's subscription.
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
            forecast: None,
            forecast_id: None,
            forecast_retry_at: None,
            forecast_retry: FORECAST_RETRY_FIRST,
            forecast_retry_first: FORECAST_RETRY_FIRST,
            forecast_silent_at: None,
            reported_at: None,
            reported_every: REPORTED_POLL_EVERY,
            reported_id: None,
            calendars: Calendars::default(),
            stage: Stage::AwaitRequired,
            next_id: 1,
            pending: HashMap::new(),
            calls: HashMap::new(),
            abandoned: HashMap::new(),
            sign_in_by: now + ANSWER_WITHIN,
            ping_at: now + PING_EVERY,
        }
    }

    /// Also subscribes to the twice-daily forecast of a weather entity, and reads when its
    /// integration last reported.
    pub fn with_forecast(mut self, entity: &'a str) -> Self {
        self.forecast = Some(entity);
        self
    }

    /// Sets the first wait before a refused forecast subscription is sent again.
    pub fn with_forecast_retry(mut self, first: Duration) -> Self {
        self.forecast_retry = first;
        self.forecast_retry_first = first;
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

    pub fn signed_in(&self) -> bool {
        matches!(self.stage, Stage::SignedIn)
    }

    /// Asks Home Assistant for something and returns its `result`: the command of this
    /// `kind`, with `extra` as its other fields. The end comes as `Event::Answered` for `call`:
    /// the answer, a refusal, or a timeout once `within` has passed. A late answer is dropped.
    /// Unlike the other commands, a late one does not end the connection: Home Assistant may be
    /// waiting on a slow integration.
    pub fn request(
        &mut self,
        call: u64,
        kind: &str,
        extra: Value,
        within: Duration,
        now: Instant,
    ) -> Option<String> {
        if !self.signed_in() {
            return None;
        }
        let id = self.next_id;
        let due = now.checked_add(within).unwrap_or(now + FAR_OFF);
        self.calls.insert(id, (call, due));
        Some(self.command(Kind::Call, kind, extra, now))
    }

    /// When `tick` next has something to do.
    pub fn deadline(&self) -> Instant {
        if !matches!(self.stage, Stage::SignedIn) {
            return self.sign_in_by;
        }
        let late = self
            .pending
            .values()
            .filter(|(kind, _)| !matches!(kind, Kind::Ping | Kind::Call))
            .map(|(_, sent)| *sent + ANSWER_WITHIN)
            .min();
        [
            late,
            self.calls.values().map(|(_, due)| *due).min(),
            Some(self.ping_at),
            self.forecast_retry_at,
            self.forecast_silent_at,
            self.reported_at,
            self.calendars.moves_at,
        ]
        .into_iter()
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
            !matches!(kind, Kind::Ping | Kind::Call) && now >= *sent + ANSWER_WITHIN
        }) {
            return broken("a command went unanswered for 30 s");
        }
        self.time_out_calls(now, &mut step);
        if now >= self.ping_at {
            let unanswered = self.pending.values().filter(|(k, _)| *k == Kind::Ping);
            if unanswered.count() >= PINGS_UNANSWERED {
                return broken("two pings went unanswered");
            }
            step.send
                .push(self.command(Kind::Ping, "ping", json!({}), now));
            self.ping_at = now + PING_EVERY;
        }
        if self.forecast_retry_at.is_some_and(|at| now >= at) {
            self.subscribe_forecast(now, &mut step);
        }
        if self.forecast_silent_at.is_some_and(|at| now >= at) {
            if let Some(id) = self.forecast_id {
                let unsubscribe = json!({ "subscription": id });
                step.send.push(self.command(
                    Kind::Unsubscribe,
                    "unsubscribe_events",
                    unsubscribe,
                    now,
                ));
            }
            self.subscribe_forecast(now, &mut step);
        }
        if self.reported_at.is_some_and(|at| now >= at) {
            self.read_reported(now, &mut step);
        }
        self.tick_calendars(now, &mut step);
        Ok(step)
    }

    /// Ends the requests whose time limit is over.
    fn time_out_calls(&mut self, now: Instant, step: &mut Step) {
        let over: Vec<u64> = (self.calls.iter())
            .filter(|(_, (_, due))| now >= *due)
            .map(|(id, _)| *id)
            .collect();
        self.abandoned.retain(|_, forget_at| now < *forget_at);
        for id in over {
            self.pending.remove(&id);
            self.abandoned.insert(id, now + FORGET_AFTER);
            if let Some((call, _)) = self.calls.remove(&id) {
                let outcome = Err(CallError::TimedOut);
                step.events.push(Event::Answered { call, outcome });
            }
        }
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
        let Some(entity) = self.forecast else { return };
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

    /// Sends the forecast subscription, and waits for its answer.
    fn subscribe_forecast(&mut self, now: Instant, step: &mut Step) {
        let Some(entity) = self.forecast else { return };
        self.forecast_id = Some(self.next_id);
        self.forecast_retry_at = None;
        self.forecast_silent_at = None;
        // `twice_daily` is what NWS gives: day and night periods.
        let forecast = json!({ "entity_id": entity, "forecast_type": "twice_daily" });
        step.send
            .push(self.command(Kind::Forecast, "weather/subscribe_forecast", forecast, now));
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
        let Ok(message) = serde_json::from_str::<Value>(text) else {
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
                self.subscribe_forecast(now, &mut step);
            }
            (Stage::AwaitOk, "auth_invalid") => return Err(Fail::Refused),
            (Stage::SignedIn, "result") => self.result(&message, now, &mut step)?,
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
                    step.events.push(Event::Entities(message["event"].clone()));
                } else if self.reported_id.is_some() && message["id"].as_u64() == self.reported_id {
                    self.reported_value(&message["event"], now, &mut step);
                } else if self.forecast_id.is_some() && message["id"].as_u64() == self.forecast_id {
                    // `null` is a forecast Home Assistant has gone without; a missing key or
                    // anything but a list is not Home Assistant's doing.
                    match message["event"].get("forecast") {
                        Some(f) if f.is_null() || f.is_array() => {
                            self.forecast_silent_at = Some(now + FORECAST_SILENT_FOR);
                            step.events.push(Event::Forecast(f.clone()));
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

    fn result(&mut self, message: &Value, now: Instant, step: &mut Step) -> Result<(), Fail> {
        if message["id"]
            .as_u64()
            .is_some_and(|id| self.abandoned.remove(&id).is_some())
        {
            return Ok(());
        }
        let Some((kind, _)) = message["id"]
            .as_u64()
            .and_then(|id| self.pending.remove(&id))
        else {
            return broken("a result answered nothing");
        };
        if let Kind::Calendar(i) = kind
            && self.calendars.lanes[i].id != message["id"].as_u64()
        {
            // The answer to a subscription that has been ended since.
            return Ok(());
        }
        if kind == Kind::Call {
            self.answer_call(message, step);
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
                Kind::Forecast => {
                    self.forecast_retry_at = Some(now + self.forecast_retry);
                    self.forecast_retry = (self.forecast_retry * 2).min(FORECAST_RETRY_LAST);
                    step.events.push(Event::ForecastRefused(code.into()));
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
                _ => {}
            }
            return Err(Fail::Broken(format!(
                "Home Assistant answered a command with an error ({code})"
            )));
        }
        if kind == Kind::Forecast {
            self.forecast_retry = self.forecast_retry_first;
            self.forecast_silent_at = Some(now + FORECAST_SILENT_FOR);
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
            step.events.push(Event::TimeZone(zone.into()));
            self.follow_zone(zone, now, step);
        }
        Ok(())
    }
}

impl Session<'_> {
    /// Ends a request with Home Assistant's answer to it.
    fn answer_call(&mut self, message: &Value, step: &mut Step) {
        let Some((call, _)) = message["id"].as_u64().and_then(|id| self.calls.remove(&id)) else {
            return;
        };
        let outcome = if message["success"] == true {
            Ok(message["result"].clone())
        } else {
            // Only the code: the message can name an entity.
            let code = error_code(&message["error"]["code"]);
            Err(CallError::Refused(code.into()))
        };
        step.events.push(Event::Answered { call, outcome });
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

//! The Home Assistant client.

pub mod calendar;
pub mod call;
pub mod forecast;
pub mod hourly;
pub mod mealie;
pub mod session;
pub mod states;

use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use jiff::Timestamp;
use protocol::{Secret, TemperatureScale};
use serde_json::Value;
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::time::error::Elapsed;
use tokio::time::{Instant, sleep, timeout, timeout_at};
use tokio_tungstenite::tungstenite::Message;

use crate::todo;
use crate::weather::temperature_unusable;
use calendar::{Answer, Answers};
use call::{Call, CallError};
use forecast::Period;
use hourly::Hour;
use session::{Backoff, Event, Fail, Session};
use states::{EntityId, States};

pub const DEFAULT_URL: &str = "ws://supervisor/core/websocket";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Home {
    pub connected: bool,
    pub time_zone: Option<String>,
    /// The house's language, as a BCP-47 tag.
    pub language: Option<String>,
    pub temperature_scale: TemperatureScale,
    pub place: Option<Place>,
}

/// Where the home is, as Home Assistant's config has it: degrees, and metres above the sea.
/// It is never logged, so it has no words of its own.
#[derive(Clone, Copy, PartialEq)]
pub struct Place {
    pub latitude: f64,
    pub longitude: f64,
    pub elevation: Option<f64>,
}

impl std::fmt::Debug for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Place")
    }
}

/// A weather entity whose twice-daily forecast periods are kept in `out`: those of the latest
/// forecast Home Assistant gave, none when it has none.
pub struct Weather {
    pub entity: EntityId,
    pub out: watch::Sender<Option<Vec<Period>>>,
    /// The hours of the latest hourly forecast, none as `out` is.
    pub hours: watch::Sender<Option<Vec<Hour>>>,
    /// The first wait before a refused subscription is tried again; it doubles up to 10 minutes.
    pub retry_first: Duration,
}

/// The calendar entities to follow, and where their answers go. An entity named more than once
/// is followed once.
pub struct Calendars {
    pub entities: Vec<EntityId>,
    /// Each followed calendar's latest answer; a calendar that has not answered yet has none.
    pub out: watch::Sender<Answers>,
    /// The first wait before a refused subscription is tried again; it doubles up to 10 minutes.
    pub retry_first: Duration,
    /// The wall clock the windows are cut from.
    pub wall: Box<dyn Fn() -> Timestamp + Send + Sync>,
    /// Notified when a device asks for the calendars now (`Session::refresh_calendars`).
    pub refresh: Arc<Notify>,
}

/// The to-do list entity to follow, and where its items go: the whole list, each time Home
/// Assistant sends it. A lost connection and a refused subscription leave the last one.
pub struct TodoList {
    pub entity: EntityId,
    pub out: watch::Sender<Option<Vec<todo::Item>>>,
}

#[derive(Debug, PartialEq)]
pub enum Fatal {
    TokenRefused,
}

/// Reconnects by itself; returns only when the token is refused.
///
/// `states` is cleared when a connection drops; the next subscription sends every state again.
/// The weather entity is subscribed too, so its state reaches `states`. `weather.out` is the
/// latest forecast's periods; `null`, an empty forecast, a refused subscription and a lost
/// connection make it none. `calendars.out` holds the latest answer of each calendar, and is
/// emptied when a connection drops. `calls` are the requests of a `call::Client`: they wait
/// while there is no connection, and those open when one drops are lost.
#[expect(
    clippy::too_many_arguments,
    reason = "each argument is a separate feed"
)]
pub async fn run(
    url: &str,
    token: Secret,
    home: watch::Sender<Home>,
    states: watch::Sender<States>,
    wanted: Vec<EntityId>,
    weather: Option<Weather>,
    calendars: Option<Calendars>,
    todo: Option<TodoList>,
    mut calls: mpsc::Receiver<Call>,
) -> Fatal {
    let mut backoff = Backoff::new();
    let mut said = Said::default();
    let out = Out {
        home: &home,
        states: &states,
        wanted: &wanted,
        weather: weather.as_ref(),
        calendars: calendars.as_ref(),
        todo: todo.as_ref(),
    };
    loop {
        let mut read_config = false;
        let Err(ended) = converse(url, &token, &out, &mut said, &mut read_config, &mut calls).await;
        home.send_modify(|h| h.connected = false);
        states.send_modify(|s| s.clear());
        // The forecast's return after a reconnect is news again.
        said.last = None;
        said.hours = None;
        if let Some(weather) = &weather {
            no_forecast(weather);
            no_hours(weather);
        }
        if let Some(calendars) = &calendars {
            calendars
                .out
                .send_if_modified(|a| std::mem::take(a) != Answers::new());
            said.calendars_failed = None;
            said.calendar_refused.clear();
            said.calendar_odd.clear();
        }
        match ended {
            Fail::Refused => {
                log::error!("Home Assistant refused the token");
                return Fatal::TokenRefused;
            }
            Fail::Broken(why) => {
                let wait = backoff.after(read_config);
                log::warn!(
                    "Home Assistant connection lost: {why}; retrying in {} ms",
                    wait.as_millis()
                );
                sleep(wait).await;
            }
        }
    }
}

/// What went wrong, without the error's own text: that can carry the URL.
fn kind(e: &tokio_tungstenite::tungstenite::Error) -> String {
    use tokio_tungstenite::tungstenite::Error;
    match e {
        Error::Io(io) => format!("i/o error, {:?}", io.kind()),
        Error::Url(_) => "bad address".into(),
        Error::Http(response) => format!("HTTP status {}", response.status()),
        Error::ConnectionClosed | Error::AlreadyClosed => "closed".into(),
        _ => "protocol error".into(),
    }
}

fn deadline(session: &Session) -> Instant {
    Instant::from_std(session.deadline())
}

/// One connection, until it fails.
async fn converse(
    url: &str,
    token: &Secret,
    out: &Out<'_>,
    said: &mut Said,
    read_config: &mut bool,
    calls: &mut mpsc::Receiver<Call>,
) -> Result<Infallible, Fail> {
    let connect = timeout(
        session::ANSWER_WITHIN,
        tokio_tungstenite::connect_async(url),
    );
    let (socket, _) = match connect.await {
        Ok(Ok(connected)) => connected,
        Ok(Err(e)) => return Err(Fail::Broken(format!("cannot connect: {}", kind(&e)))),
        Err(_) => return Err(Fail::Broken("cannot connect: timed out".into())),
    };
    let (mut tx, mut rx) = socket.split();
    let Out {
        wanted,
        weather,
        calendars,
        todo,
        ..
    } = *out;
    // The weather entity's state is subscribed too, for the current temperature, and the
    // to-do list's, which says when its subscription has to be made again.
    let mut subscribed = wanted.to_vec();
    let more = [weather.map(|w| &w.entity), todo.map(|t| &t.entity)];
    for entity in more.into_iter().flatten() {
        if !subscribed.contains(entity) {
            subscribed.push(entity.clone());
        }
    }
    let mut session = Session::new(token, &subscribed, Instant::now().into_std());
    if let Some(todo) = todo {
        session = session.with_todo(&todo.entity);
    }
    if let Some(weather) = weather {
        session = session
            .with_forecast(&weather.entity)
            .with_hours(&weather.entity)
            .with_forecast_retry(weather.retry_first);
    }
    if let Some(calendars) = calendars {
        session = session
            .with_calendars(&calendars.entities, &*calendars.wall)
            .with_calendar_retry(calendars.retry_first);
    }
    // The first entities event holds every entity that exists, so it settles which are missing.
    let mut counted = wanted.is_empty();
    // Dropped with the connection, which ends each as `Lost`.
    let mut waiting = Waiting::new();
    loop {
        let next = tokio::select! {
            next = timeout_at(deadline(&session), rx.next()) => Heard::Socket(next),
            () = refresh_asked(calendars) => Heard::Refresh,
            Some(call) = calls.recv(), if session.signed_in() => Heard::Call(call),
        };
        // Read once the wait has ended: a command stamped with the time before the wait would
        // count the wait against its answer window.
        let now = Instant::now().into_std();
        let step = match next {
            Heard::Refresh => session.refresh_calendars(now),
            Heard::Call(call) => {
                // A caller that has given up is forgotten, and not served: a service must not
                // run late.
                waiting.retain(|_, reply| !reply.is_closed());
                if call.reply.is_closed() {
                    continue;
                }
                let (id, step) = session.request(&call.kind, call.extra, now);
                waiting.insert(id, call.reply);
                step
            }
            Heard::Socket(Err(_)) => session.tick(now)?,
            Heard::Socket(Ok(Some(Ok(Message::Text(text))))) => {
                session.on_text(text.as_str(), now)?
            }
            Heard::Socket(Ok(Some(Ok(Message::Close(_)))) | Ok(None)) => {
                return Err(Fail::Broken("closed by Home Assistant".into()));
            }
            Heard::Socket(Ok(Some(Ok(_)))) => continue,
            Heard::Socket(Ok(Some(Err(e)))) => {
                return Err(Fail::Broken(format!("socket error: {}", kind(&e))));
            }
        };
        *read_config |= publish(step.events, out, &mut counted, said, &mut waiting);
        for text in step.send {
            // A peer that stops reading must not hang the client.
            match timeout_at(deadline(&session), tx.send(Message::text(text))).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => return Err(Fail::Broken(format!("cannot send: {}", kind(&e)))),
                Err(_) => return Err(Fail::Broken("cannot send: timed out".into())),
            }
        }
    }
}

/// What ended a connection's wait.
enum Heard {
    /// The socket's next message, or the session's deadline.
    Socket(Result<Option<Result<Message, tokio_tungstenite::tungstenite::Error>>, Elapsed>),
    /// A device asked for the calendars now.
    Refresh,
    Call(Call),
}

/// The callers of the requests sent on a connection, by command id.
type Waiting = HashMap<u64, oneshot::Sender<Result<Value, CallError>>>;

/// Completes when a device asks for the calendars now; never when none are followed.
async fn refresh_asked(calendars: Option<&Calendars>) {
    match calendars {
        Some(calendars) => calendars.refresh.notified().await,
        None => std::future::pending().await,
    }
}

/// Where events go.
struct Out<'a> {
    home: &'a watch::Sender<Home>,
    states: &'a watch::Sender<States>,
    wanted: &'a [EntityId],
    weather: Option<&'a Weather>,
    calendars: Option<&'a Calendars>,
    todo: Option<&'a TodoList>,
}

/// What the forecast log lines last said: a line is for a change, not for every update.
#[derive(Default)]
struct Said {
    last: Option<Status>,
    /// As `last`, for the hourly forecast.
    hours: Option<Status>,
    unknown_condition: bool,
    skipped_periods: bool,
    bad_temperature: bool,
    bad_reading: bool,
    /// How many calendars were failed when the calendar line was last at info.
    calendars_failed: Option<usize>,
    /// The code of each calendar's last refusal, until a list answers for it. A calendar is
    /// named by its entity here; no line says it.
    calendar_refused: HashMap<String, String>,
    /// The calendars whose odd answer has been warned of, until a valid one comes.
    calendar_odd: HashSet<String>,
    /// The to-do list's refusal has been warned of, until a list comes, and its items left
    /// out, until a list has none.
    todo_refused: bool,
    todo_odd: bool,
}

#[derive(Clone, PartialEq)]
enum Status {
    Have,
    Null,
    /// A forecast came, but none of its periods could be used.
    Unusable,
    /// Refused, with Home Assistant's error code: another code is another cause.
    Refused(String),
}

impl Said {
    /// True when `now` differs from the last status, which it then becomes.
    fn changed(&mut self, now: Status) -> bool {
        self.last.replace(now.clone()) != Some(now)
    }
}

/// True when the events include the config.
fn publish(
    events: Vec<Event>,
    out: &Out,
    counted: &mut bool,
    said: &mut Said,
    waiting: &mut Waiting,
) -> bool {
    let Out {
        home,
        states,
        wanted,
        weather,
        calendars,
        todo,
    } = *out;
    let mut read_config = false;
    for event in events {
        match event {
            Event::Answered { id, outcome } => {
                if let Some(reply) = waiting.remove(&id) {
                    // A caller that has given up is not there to take it.
                    let _ = reply.send(outcome.map_err(CallError::Refused));
                }
            }
            Event::SignedIn => {
                log::info!("signed in to Home Assistant");
                home.send_modify(|h| h.connected = true);
            }
            Event::Config {
                time_zone,
                language,
                temperature_scale,
                place,
            } => {
                read_config = true;
                home.send_modify(|h| {
                    (h.time_zone, h.language) = (Some(time_zone), language);
                    (h.temperature_scale, h.place) = (temperature_scale, place);
                });
            }
            Event::Reported(at) => {
                if let Some(weather) = weather {
                    states.send_if_modified(|s| {
                        let news = at.is_some_and(|at| s.report(&weather.entity, at));
                        s.end_report_read() | news
                    });
                    if at.is_some() {
                        log::trace!("the weather entity's last report was read");
                    }
                }
            }
            Event::Forecast(items) => {
                if let Some(weather) = weather {
                    forecast_arrived(&items, weather, said);
                }
            }
            Event::Hours(items) => {
                if let Some(weather) = weather {
                    hours_arrived(&items, weather, said);
                }
            }
            Event::HoursRefused(code) => {
                if let Some(weather) = weather {
                    no_hours(weather);
                }
                let now = Some(Status::Refused(code.clone()));
                if said.hours != now {
                    log::warn!(
                        "Home Assistant refused the hourly forecast subscription ({code}): \
                         no weather page; trying again later"
                    );
                    said.hours = now;
                }
            }
            Event::ForecastRefused(code) => {
                if let Some(weather) = weather {
                    no_forecast(weather);
                }
                // The entity and the code's message are left out: the entity names the house.
                let why = match code.as_str() {
                    "invalid_entity_id" | "forecast_not_supported" => {
                        ": the weather entity is missing or has no twice-daily forecast"
                    }
                    _ => "",
                };
                if said.changed(Status::Refused(code.clone())) {
                    log::warn!(
                        "Home Assistant refused the forecast subscription ({code}){why}; \
                         trying again later"
                    );
                } else {
                    log::trace!("Home Assistant refused the forecast subscription again ({code})");
                }
            }
            Event::Todo(listed) => {
                if let Some(todo) = todo {
                    let items = todo::items(&listed);
                    let odd = items.len() != listed.as_array().map_or(0, Vec::len);
                    if odd && !said.todo_odd {
                        log::warn!("to-do list: items with no summary or no uid are left out");
                    }
                    (said.todo_odd, said.todo_refused) = (odd, false);
                    todo.out.send_if_modified(|held| {
                        let news = held.as_ref() != Some(&items);
                        if news {
                            *held = Some(items);
                        }
                        news
                    });
                }
            }
            // The entity and the code's message are left out: the entity names the house.
            Event::TodoRefused(code) => {
                if !std::mem::replace(&mut said.todo_refused, true) {
                    log::warn!(
                        "Home Assistant refused the to-do list subscription ({code}); \
                         trying again later"
                    );
                }
            }
            Event::Calendar { entity, events } => {
                if let Some(calendars) = calendars {
                    calendar_arrived(entity, events.as_ref(), calendars, said);
                }
            }
            Event::CalendarRefused { entity, code } => {
                if let Some(calendars) = calendars {
                    // The entity and the code's message are left out: they name the house.
                    let known = said.calendar_refused.insert(entity.clone(), code.clone());
                    if known.as_ref() != Some(&code) {
                        log::warn!(
                            "Home Assistant refused a calendar subscription ({code}); \
                             trying again later"
                        );
                    } else {
                        log::trace!(
                            "Home Assistant refused a calendar subscription again ({code})"
                        );
                    }
                    keep_answer(entity, Answer::Failed, calendars, said);
                }
            }
            Event::CalendarsAsked(window) => {
                if let Some(calendars) = calendars {
                    calendars.out.send_modify(|held| held.ask(&window));
                }
            }
            Event::CalendarsWithoutZone => {
                if let Some(calendars) = calendars {
                    let failed = calendar::distinct(&calendars.entities)
                        .into_iter()
                        .map(|entity| (entity.to_string(), Answer::Failed));
                    keep_answers(failed, calendars, said);
                }
            }
            Event::Entities(event) => {
                let mut missing = 0;
                let mut bad = None;
                states.send_modify(|s| {
                    let changed = s.apply(&event);
                    missing = wanted.iter().filter(|id| s.get(id).is_none()).count();
                    if let Some(w) = weather.filter(|w| changed.contains(&w.entity)) {
                        bad = Some(s.get(&w.entity).is_some_and(temperature_unusable));
                    }
                });
                if let Some(bad) = bad {
                    // Warned once while it lasts. The value is left out: it is the house's.
                    if bad && !said.bad_reading {
                        log::warn!(
                            "the weather entity's temperature is not a number, or is out of range"
                        );
                    }
                    said.bad_reading = bad;
                }
                if !std::mem::replace(counted, true) && missing > 0 {
                    // No IDs: they name the house.
                    log::warn!(
                        "Home Assistant has no state for {missing} of the {} entities wanted",
                        wanted.len()
                    );
                }
            }
        }
    }
    read_config
}

/// Makes the periods none. The device is not told yet: it keeps what it last received until its
/// own staleness rule hides it.
fn no_forecast(weather: &Weather) {
    weather.out.send_if_modified(|p| p.take().is_some());
}

/// As `no_forecast`, for the hours.
fn no_hours(weather: &Weather) {
    weather.hours.send_if_modified(|h| h.take().is_some());
}

fn hours_arrived(items: &serde_json::Value, weather: &Weather, said: &mut Said) {
    let hours = hourly::parse(items);
    let now = if hours.is_empty() {
        Status::Null
    } else {
        Status::Have
    };
    if said.hours.as_ref() != Some(&now) {
        log::info!("the hourly forecast has {} hours", hours.len());
        said.hours = Some(now);
    }
    if hours.is_empty() {
        no_hours(weather);
    } else {
        weather.hours.send_replace(Some(hours));
    }
}

fn forecast_arrived(items: &serde_json::Value, weather: &Weather, said: &mut Said) {
    let parsed = forecast::parse(items);
    if parsed.skipped > 0 && !std::mem::replace(&mut said.skipped_periods, true) {
        log::warn!(
            "skipped {} forecast periods that lack a usable time or a day/night flag",
            parsed.skipped
        );
    }
    if parsed.bad_temperature > 0 && !std::mem::replace(&mut said.bad_temperature, true) {
        log::warn!(
            "{} forecast periods have a temperature that is not a number, or is out of range; sent as none",
            parsed.bad_temperature
        );
    }
    if parsed.unknown > 0 && !std::mem::replace(&mut said.unknown_condition, true) {
        log::warn!(
            "{} forecast periods have a condition word not known here; sent as none",
            parsed.unknown
        );
    }
    if parsed.periods.is_empty() {
        no_forecast(weather);
        if parsed.skipped > 0 {
            if said.changed(Status::Unusable) {
                log::info!("Home Assistant's forecast has no usable periods now");
            }
        } else if said.changed(Status::Null) {
            // `null` is what Home Assistant sends for a forecast it has gone without.
            log::info!("Home Assistant has no forecast now");
        }
        return;
    }
    if said.changed(Status::Have) {
        log::info!("the forecast arrived: {} periods", parsed.periods.len());
    } else {
        log::trace!("the forecast changed: {} periods", parsed.periods.len());
    }
    weather.out.send_replace(Some(parsed.periods));
}

/// Keeps what a calendar's event says.
fn calendar_arrived(
    entity: String,
    events: Option<&serde_json::Value>,
    calendars: &Calendars,
    said: &mut Said,
) {
    let answer = match Answer::read(events) {
        Ok(answer) => {
            said.calendar_odd.remove(&entity);
            answer
        }
        Err(_) => {
            // Nothing of the answer is logged: it holds the house's events.
            if said.calendar_odd.insert(entity.clone()) {
                log::warn!(
                    "a calendar's events were neither a list nor null; \
                     the calendar counts as failed"
                );
            } else {
                log::trace!("a calendar's events were again neither a list nor null");
            }
            Answer::Failed
        }
    };
    if matches!(answer, Answer::Events(_)) {
        said.calendar_refused.remove(&entity);
    }
    keep_answer(entity, answer, calendars, said);
}

/// Makes `answer` the calendar's latest, and counts the calendars: at info when the number
/// failed changes, at trace otherwise.
fn keep_answer(entity: String, answer: Answer, calendars: &Calendars, said: &mut Said) {
    keep_answers([(entity, answer)], calendars, said);
}

/// As `keep_answer`, for several calendars, counted once.
fn keep_answers(
    answers: impl IntoIterator<Item = (String, Answer)>,
    calendars: &Calendars,
    said: &mut Said,
) {
    calendars.out.send_if_modified(|held| {
        let mut modified = false;
        for (entity, answer) in answers {
            modified |= held.insert(entity, answer.clone()).as_ref() != Some(&answer);
        }
        modified
    });
    let followed = calendar::distinct(&calendars.entities).len();
    let failed = calendars
        .out
        .borrow()
        .values()
        .filter(|a| **a == Answer::Failed)
        .count();
    if said.calendars_failed.replace(failed) == Some(failed) {
        log::trace!("calendars: {followed} followed, {failed} failed");
    } else {
        log::info!("calendars: {followed} followed, {failed} failed");
    }
}

#[cfg(test)]
mod tests {
    use protocol::UtcMillis;

    use super::*;

    /// As when the silence guard's new subscription is refused on a connection that stays up.
    #[test]
    fn a_refusal_makes_held_periods_none() {
        let (home, _) = watch::channel(Home::default());
        let (states, _) = watch::channel(States::default());
        let held = vec![Period {
            start: UtcMillis(0),
            daytime: true,
            temperature: Some(7),
            chance: None,
            condition: None,
        }];
        let (periods, held_rx) = watch::channel(Some(held));
        let weather = Weather {
            entity: "weather.example".into(),
            out: periods,
            hours: watch::channel(None).0,
            retry_first: Duration::from_secs(1),
        };
        let out = Out {
            home: &home,
            states: &states,
            wanted: &[],
            weather: Some(&weather),
            calendars: None,
            todo: None,
        };
        let refused = vec![Event::ForecastRefused("invalid_entity_id".into())];
        publish(
            refused,
            &out,
            &mut true,
            &mut Said::default(),
            &mut Waiting::new(),
        );
        assert_eq!(*held_rx.borrow(), None);
    }
}

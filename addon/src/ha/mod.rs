//! The Home Assistant client.

pub mod forecast;
pub mod session;
pub mod states;

use std::convert::Infallible;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use jiff::tz::TimeZone;
use protocol::Secret;
use protocol::weather::Reading;
use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout, timeout_at};
use tokio_tungstenite::tungstenite::Message;

use crate::weather::{forecast as forecast_of, reading};
use forecast::Period;
use session::{Backoff, Event, Fail, Session};
use states::{EntityId, State, States};

pub const DEFAULT_URL: &str = "ws://supervisor/core/websocket";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Home {
    pub connected: bool,
    pub time_zone: Option<String>,
}

/// A weather entity whose twice-daily forecast, with its temperature, is kept in `out`.
pub struct Weather {
    pub entity: EntityId,
    pub out: watch::Sender<Option<protocol::weather::Forecast>>,
    /// The first wait before a refused subscription is tried again; it doubles up to 10 minutes.
    pub retry_first: Duration,
}

#[derive(Debug, PartialEq)]
pub enum Fatal {
    TokenRefused,
}

/// Reconnects by itself; returns only when the token is refused.
///
/// `states` is cleared when a connection drops; the next subscription sends every state again.
/// The weather entity is subscribed too. `weather.out` is none until the time zone, a forecast and
/// the entity's state are all known. After that a new forecast replaces it; `null`, an empty
/// forecast, a refused subscription and a lost connection leave it alone.
pub async fn run(
    url: &str,
    token: Secret,
    home: watch::Sender<Home>,
    states: watch::Sender<States>,
    wanted: Vec<EntityId>,
    weather: Option<Weather>,
) -> Fatal {
    let mut backoff = Backoff::new();
    let mut said = Said::default();
    let mut kept = Kept::default();
    let out = Out {
        home: &home,
        states: &states,
        wanted: &wanted,
        weather: weather.as_ref(),
    };
    loop {
        let mut read_config = false;
        let Err(ended) = converse(url, &token, &out, &mut said, &mut kept, &mut read_config).await;
        home.send_modify(|h| h.connected = false);
        states.send_modify(|s| s.clear());
        // The forecast's return after a reconnect is news again.
        said.last = None;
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
    kept: &mut Kept,
    read_config: &mut bool,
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
        wanted, weather, ..
    } = *out;
    // The weather entity's state is needed for the forecast, so it is subscribed too.
    let mut subscribed = wanted.to_vec();
    if let Some(weather) = weather.filter(|w| !wanted.contains(&w.entity)) {
        subscribed.push(weather.entity.clone());
    }
    let mut session = Session::new(token, &subscribed, Instant::now().into_std());
    if let Some(weather) = weather {
        session = session
            .with_forecast(&weather.entity)
            .with_forecast_retry(weather.retry_first);
    }
    // The first entities event holds every entity that exists, so it settles which are missing.
    let mut counted = wanted.is_empty();
    loop {
        let now = Instant::now().into_std();
        let step = match timeout_at(deadline(&session), rx.next()).await {
            Err(_) => session.tick(now)?,
            Ok(Some(Ok(Message::Text(text)))) => session.on_text(text.as_str(), now)?,
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) => {
                return Err(Fail::Broken("closed by Home Assistant".into()));
            }
            Ok(Some(Ok(_))) => continue,
            Ok(Some(Err(e))) => return Err(Fail::Broken(format!("socket error: {}", kind(&e)))),
        };
        *read_config |= publish(step.events, out, &mut counted, said, kept);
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

/// Where events go.
struct Out<'a> {
    home: &'a watch::Sender<Home>,
    states: &'a watch::Sender<States>,
    wanted: &'a [EntityId],
    weather: Option<&'a Weather>,
}

/// What the forecast log lines last said: a line is for a change, not for every update.
#[derive(Default)]
struct Said {
    last: Option<Status>,
    unknown_condition: bool,
    skipped_periods: bool,
    bad_temperature: bool,
    bad_zone: bool,
}

#[derive(Clone, PartialEq)]
enum Status {
    Have,
    Null,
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
    kept: &mut Kept,
) -> bool {
    let Out {
        home,
        states,
        wanted,
        weather,
    } = *out;
    let mut read_config = false;
    for event in events {
        match event {
            Event::SignedIn => {
                log::info!("signed in to Home Assistant");
                home.send_modify(|h| h.connected = true);
            }
            Event::TimeZone(zone) => {
                read_config = true;
                if let Some(weather) = weather {
                    kept.zone = zone_of(&zone, said);
                    kept.send(weather);
                }
                home.send_modify(|h| h.time_zone = Some(zone));
            }
            Event::Forecast(items) => {
                if let Some(weather) = weather {
                    let entity = states.borrow().get(&weather.entity).cloned();
                    forecast_arrived(&items, weather, entity, said, kept);
                }
            }
            Event::ForecastRefused(code) => {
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
            Event::Entities(event) => {
                let mut missing = 0;
                let mut entity = None;
                states.send_modify(|s| {
                    let changed = s.apply(&event);
                    missing = wanted.iter().filter(|id| s.get(id).is_none()).count();
                    if let Some(w) = weather.filter(|w| changed.contains(&w.entity)) {
                        entity = s.get(&w.entity).cloned();
                    }
                });
                if let (Some(weather), Some(entity)) = (weather, entity) {
                    kept.entity_arrived(entity);
                    kept.send(weather);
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

fn forecast_arrived(
    items: &serde_json::Value,
    weather: &Weather,
    entity: Option<State>,
    said: &mut Said,
    kept: &mut Kept,
) {
    let Some(parsed) = forecast::parse(items) else {
        // `null` is what Home Assistant sends for a forecast it has gone without.
        if said.changed(Status::Null) {
            log::info!("Home Assistant has no forecast now");
        }
        return;
    };
    if parsed.skipped > 0 && !std::mem::replace(&mut said.skipped_periods, true) {
        log::warn!(
            "skipped {} forecast periods that lack a time or a day/night flag",
            parsed.skipped
        );
    }
    if parsed.bad_temperature > 0 && !std::mem::replace(&mut said.bad_temperature, true) {
        log::warn!(
            "{} forecast periods have a temperature that is not whole degrees; sent as none",
            parsed.bad_temperature
        );
    }
    if parsed.unknown > 0 && !std::mem::replace(&mut said.unknown_condition, true) {
        log::warn!(
            "{} forecast periods have a condition word not known here; sent as none",
            parsed.unknown
        );
    }
    if said.changed(Status::Have) {
        log::info!("the forecast arrived: {} periods", parsed.periods.len());
    } else {
        log::trace!("the forecast changed: {} periods", parsed.periods.len());
    }
    kept.forecast_arrived(parsed.periods, entity);
    kept.send(weather);
}

/// None, logged once, when the name is not in the tz database: never a guessed zone.
fn zone_of(name: &str, said: &mut Said) -> Option<TimeZone> {
    let zone = TimeZone::get(name).ok();
    // The name is not logged: it can say where the house is.
    if zone.is_none() && !std::mem::replace(&mut said.bad_zone, true) {
        log::warn!("Home Assistant's time zone is not in the tz database; no forecast is built");
    }
    zone
}

/// What the forecast is built from, kept across connections.
#[derive(Default)]
struct Kept {
    zone: Option<TimeZone>,
    /// The latest non-empty forecast.
    periods: Option<Vec<Period>>,
    /// The entity's state when `periods` arrived, which dates the forecast; none until the
    /// state has arrived.
    basis: Option<State>,
    /// The latest temperature the entity gave.
    current: Option<Reading>,
}

impl Kept {
    fn forecast_arrived(&mut self, periods: Vec<Period>, entity: Option<State>) {
        if !periods.is_empty() {
            self.periods = Some(periods);
            self.basis = entity;
        }
    }

    /// A later state updates the temperature only; the forecast keeps its date.
    fn entity_arrived(&mut self, entity: State) {
        if let Some(reading) = reading(&entity) {
            self.current = Some(reading);
        }
        if self.periods.is_some() && self.basis.is_none() {
            self.basis = Some(entity);
        }
    }

    /// Puts the forecast in `out` when it can be built and has changed.
    fn send(&self, weather: &Weather) {
        let (Some(zone), Some(periods), Some(basis)) = (&self.zone, &self.periods, &self.basis)
        else {
            return;
        };
        let mut built = forecast_of(periods, basis, zone);
        built.current = self.current;
        weather.out.send_if_modified(|held| {
            let changed = *held != Some(built);
            if changed {
                *held = Some(built);
            }
            changed
        });
    }
}

//! The Home Assistant client.

pub mod forecast;
pub mod session;
pub mod states;

use std::convert::Infallible;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use protocol::Secret;
use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout, timeout_at};
use tokio_tungstenite::tungstenite::Message;

use crate::weather::temperature_unusable;
use forecast::Period;
use session::{Backoff, Event, Fail, Session};
use states::{EntityId, States};

pub const DEFAULT_URL: &str = "ws://supervisor/core/websocket";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Home {
    pub connected: bool,
    pub time_zone: Option<String>,
}

/// A weather entity whose twice-daily forecast periods are kept in `out`: those of the latest
/// forecast Home Assistant gave, none when it has none.
pub struct Weather {
    pub entity: EntityId,
    pub out: watch::Sender<Option<Vec<Period>>>,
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
/// The weather entity is subscribed too, so its state reaches `states`. `weather.out` is the
/// latest forecast's periods; `null`, an empty forecast, a refused subscription and a lost
/// connection make it none.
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
    let out = Out {
        home: &home,
        states: &states,
        wanted: &wanted,
        weather: weather.as_ref(),
    };
    loop {
        let mut read_config = false;
        let Err(ended) = converse(url, &token, &out, &mut said, &mut read_config).await;
        home.send_modify(|h| h.connected = false);
        states.send_modify(|s| s.clear());
        // The forecast's return after a reconnect is news again.
        said.last = None;
        if let Some(weather) = &weather {
            no_forecast(weather);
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
    // The weather entity's state is subscribed too, for the current temperature.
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
        *read_config |= publish(step.events, out, &mut counted, said);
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
    bad_reading: bool,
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
fn publish(events: Vec<Event>, out: &Out, counted: &mut bool, said: &mut Said) -> bool {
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
                home.send_modify(|h| h.time_zone = Some(zone));
            }
            Event::Forecast(items) => {
                if let Some(weather) = weather {
                    forecast_arrived(&items, weather, said);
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
                // Warned once while it lasts; a usable temperature lets the next fault be said.
                match bad {
                    Some(true) if !std::mem::replace(&mut said.bad_reading, true) => {
                        // The value is left out: it is the house's.
                        log::warn!(
                            "the weather entity's temperature is not a number, or is out of range"
                        );
                    }
                    Some(false) => said.bad_reading = false,
                    _ => {}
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

fn forecast_arrived(items: &serde_json::Value, weather: &Weather, said: &mut Said) {
    // `null` is what Home Assistant sends for a forecast it has gone without.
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
            condition: None,
        }];
        let (periods, held_rx) = watch::channel(Some(held));
        let weather = Weather {
            entity: "weather.example".into(),
            out: periods,
            retry_first: Duration::from_secs(1),
        };
        let out = Out {
            home: &home,
            states: &states,
            wanted: &[],
            weather: Some(&weather),
        };
        let refused = vec![Event::ForecastRefused("invalid_entity_id".into())];
        publish(refused, &out, &mut true, &mut Said::default());
        assert_eq!(*held_rx.borrow(), None);
    }
}

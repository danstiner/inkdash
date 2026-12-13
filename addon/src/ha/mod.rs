//! The Home Assistant client.

pub mod session;
pub mod states;

use std::convert::Infallible;

use futures_util::{SinkExt, StreamExt};
use protocol::Secret;
use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout, timeout_at};
use tokio_tungstenite::tungstenite::Message;

use session::{Backoff, Event, Fail, Session};
use states::{EntityId, States};

pub const DEFAULT_URL: &str = "ws://supervisor/core/websocket";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Home {
    pub connected: bool,
    pub time_zone: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum Fatal {
    TokenRefused,
}

/// Reconnects by itself; returns only when the token is refused.
///
/// `states` is cleared when a connection drops; the next subscription sends every state again.
pub async fn run(
    url: &str,
    token: Secret,
    home: watch::Sender<Home>,
    states: watch::Sender<States>,
    wanted: Vec<EntityId>,
) -> Fatal {
    let mut backoff = Backoff::new();
    loop {
        let mut read_config = false;
        let Err(ended) = converse(url, &token, &wanted, &home, &states, &mut read_config).await;
        home.send_modify(|h| h.connected = false);
        states.send_modify(|s| s.clear());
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
    wanted: &[EntityId],
    home: &watch::Sender<Home>,
    states: &watch::Sender<States>,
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
    let mut session = Session::new(token, wanted, Instant::now().into_std());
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
        *read_config |= publish(step.events, home, states, wanted, &mut counted);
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

/// True when the events include the config.
fn publish(
    events: Vec<Event>,
    home: &watch::Sender<Home>,
    states: &watch::Sender<States>,
    wanted: &[EntityId],
    counted: &mut bool,
) -> bool {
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
            Event::Entities(event) => {
                let mut missing = 0;
                states.send_modify(|s| {
                    s.apply(&event);
                    missing = wanted.iter().filter(|id| s.get(id).is_none()).count();
                });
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

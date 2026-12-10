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
pub struct House {
    pub connected: bool,
    pub time_zone: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum Fatal {
    TokenRefused,
}

/// Reconnects by itself; returns only when the token is refused.
///
/// `states` is emptied whenever the connection ends; each connection subscribes to `wanted` again.
pub async fn run(
    url: &str,
    token: Secret,
    house: watch::Sender<House>,
    states: watch::Sender<States>,
    wanted: Vec<EntityId>,
) -> Fatal {
    let mut backoff = Backoff::new();
    loop {
        let mut read_config = false;
        let Err(ended) = converse(url, &token, &wanted, &house, &states, &mut read_config).await;
        house.send_modify(|h| h.connected = false);
        states.send_modify(|s| s.clear());
        match ended {
            Fail::Refused => {
                log::error!("Home Assistant refused the token");
                return Fatal::TokenRefused;
            }
            Fail::Broken(why) => log::warn!("Home Assistant connection lost: {why}"),
        }
        let wait = backoff.after(read_config);
        log::info!("retrying in {} s", wait.as_secs());
        sleep(wait).await;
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
    house: &watch::Sender<House>,
    states: &watch::Sender<States>,
    read_config: &mut bool,
) -> Result<Infallible, Fail> {
    let connect = timeout(
        session::ANSWER_WITHIN,
        tokio_tungstenite::connect_async(url),
    );
    let (socket, _) = match connect.await {
        Ok(Ok(connected)) => connected,
        Ok(Err(e)) => return Err(Fail::Broken(format!("cannot connect: {e}"))),
        Err(_) => return Err(Fail::Broken("cannot connect: timed out".into())),
    };
    let (mut tx, mut rx) = socket.split();
    let mut session = Session::new(token, wanted, Instant::now().into_std());
    loop {
        let now = Instant::now().into_std();
        let step = match timeout_at(deadline(&session), rx.next()).await {
            Err(_) => session.tick(now)?,
            Ok(Some(Ok(Message::Text(text)))) => session.on_text(text.as_str(), now)?,
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) => {
                return Err(Fail::Broken("closed by Home Assistant".into()));
            }
            Ok(Some(Ok(_))) => continue,
            Ok(Some(Err(e))) => return Err(Fail::Broken(format!("socket error: {e}"))),
        };
        *read_config |= publish(step.events, house, states);
        for text in step.send {
            // A peer that stops reading must not hang the client.
            match timeout_at(deadline(&session), tx.send(Message::text(text))).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => return Err(Fail::Broken(format!("cannot send: {e}"))),
                Err(_) => return Err(Fail::Broken("cannot send: timed out".into())),
            }
        }
    }
}

/// True when the events include the config.
fn publish(
    events: Vec<Event>,
    house: &watch::Sender<House>,
    states: &watch::Sender<States>,
) -> bool {
    let mut read_config = false;
    for event in events {
        match event {
            Event::SignedIn => {
                log::info!("signed in to Home Assistant");
                house.send_modify(|h| h.connected = true);
            }
            Event::TimeZone(zone) => {
                read_config = true;
                house.send_modify(|h| h.time_zone = Some(zone));
            }
            Event::Entities(event) => {
                states.send_modify(|s| {
                    s.apply(&event);
                });
            }
        }
    }
    read_config
}

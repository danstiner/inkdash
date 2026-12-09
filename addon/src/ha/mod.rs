//! The Home Assistant client: signs in, reads the config and follows its changes.

pub mod session;

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use protocol::Secret;
use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout, timeout_at};
use tokio_tungstenite::tungstenite::Message;

use session::{Event, Fail, Session};

/// The Supervisor's proxy to Home Assistant's WebSocket API.
pub const DEFAULT_URL: &str = "ws://supervisor/core/websocket";

const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct House {
    pub connected: bool,
    pub time_zone: Option<String>,
}

/// Why `run` ended.
#[derive(Debug, PartialEq)]
pub enum Fatal {
    TokenRefused,
}

/// Runs until the token is refused. Publishes what it learns; reconnects by itself.
pub async fn run(url: &str, token: Secret, house: watch::Sender<House>) -> Fatal {
    let mut wait = FIRST_RETRY;
    loop {
        let mut signed_in = false;
        let ended = connection(url, &token, &house, &mut signed_in).await;
        house.send_modify(|h| h.connected = false);
        match ended {
            Fail::Refused => {
                log::error!("Home Assistant refused the token");
                return Fatal::TokenRefused;
            }
            Fail::Broken(why) => log::warn!("Home Assistant connection lost: {why}"),
        }
        if signed_in {
            wait = FIRST_RETRY;
        }
        log::info!("retrying in {} s", wait.as_secs());
        sleep(wait).await;
        wait = (wait * 2).min(LAST_RETRY);
    }
}

/// One connection, until it ends; `signed_in` says whether it got that far.
async fn connection(
    url: &str,
    token: &Secret,
    house: &watch::Sender<House>,
    signed_in: &mut bool,
) -> Fail {
    match converse(url, token, house, signed_in).await {
        Err(fail) => fail,
        Ok(never) => match never {},
    }
}

async fn converse(
    url: &str,
    token: &Secret,
    house: &watch::Sender<House>,
    signed_in: &mut bool,
) -> Result<std::convert::Infallible, Fail> {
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
    let mut session = Session::new(token, Instant::now());
    loop {
        let step = match timeout_at(session.deadline(), rx.next()).await {
            Err(_) => session.tick(Instant::now())?,
            Ok(Some(Ok(Message::Text(text)))) => session.on_text(text.as_str(), Instant::now())?,
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) => {
                return Err(Fail::Broken("closed by Home Assistant".into()));
            }
            Ok(Some(Ok(_))) => continue,
            Ok(Some(Err(e))) => return Err(Fail::Broken(format!("socket error: {e}"))),
        };
        *signed_in |= publish(step.events, house);
        for text in step.send {
            tx.send(Message::text(text))
                .await
                .map_err(|e| Fail::Broken(format!("cannot send: {e}")))?;
        }
    }
}

/// Publishes the events; whether one was the sign-in.
fn publish(events: Vec<Event>, house: &watch::Sender<House>) -> bool {
    let mut signed_in = false;
    for event in events {
        match event {
            Event::SignedIn => {
                signed_in = true;
                log::info!("signed in to Home Assistant");
                house.send_modify(|h| h.connected = true);
            }
            Event::TimeZone(zone) => house.send_modify(|h| h.time_zone = Some(zone)),
        }
    }
    signed_in
}

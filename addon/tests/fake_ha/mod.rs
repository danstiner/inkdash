//! A Home Assistant that replays `fixtures/ha/*.json`, whose values are invented.

#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;

/// What the fake does with one connection.
#[derive(Clone, Copy)]
pub enum Behaviour {
    /// Accepts the connection and drops it before the handshake.
    Drop,
    /// Answers the token with `auth_invalid`.
    Refuse,
    /// Signs in and answers everything.
    Serve,
    /// Signs in, then says nothing more.
    Mute,
    /// Signs in, then closes.
    SignInThenClose,
}

pub struct Fake {
    pub url: String,
    /// Every message the client sent, in order.
    pub seen: Arc<Mutex<Vec<Value>>>,
    /// When each connection arrived.
    pub connects: Arc<Mutex<Vec<Instant>>>,
    zone: Arc<Mutex<String>>,
    change: broadcast::Sender<()>,
}

/// A fixture, with its `id` set when it has one.
pub fn fixture(name: &str, id: u64) -> Value {
    let path = format!(
        "{}/tests/fixtures/ha/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut value: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    if value.get("id").is_some() {
        value["id"] = id.into();
    }
    value
}

impl Fake {
    /// Serves connection n as `script[n]`; the last entry covers the rest.
    pub async fn start(script: Vec<Behaviour>) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fake = Fake {
            url: format!("ws://{}", listener.local_addr().unwrap()),
            seen: Arc::default(),
            connects: Arc::default(),
            zone: Arc::new(Mutex::new("Europe/Berlin".into())),
            change: broadcast::channel(8).0,
        };
        let (seen, connects) = (fake.seen.clone(), fake.connects.clone());
        let (zone, change) = (fake.zone.clone(), fake.change.clone());
        tokio::spawn(async move {
            let mut n = 0;
            while let Ok((tcp, _)) = listener.accept().await {
                connects.lock().unwrap().push(Instant::now());
                let behaviour = script[n.min(script.len() - 1)];
                n += 1;
                if matches!(behaviour, Behaviour::Drop) {
                    continue;
                }
                let conn = Conn {
                    seen: seen.clone(),
                    zone: zone.clone(),
                    change: change.subscribe(),
                };
                tokio::spawn(async move {
                    if let Ok(ws) = tokio_tungstenite::accept_async(tcp).await {
                        conn.serve(ws, behaviour).await;
                    }
                });
            }
        });
        fake
    }

    /// The time zone the next `get_config` reports.
    pub fn set_time_zone(&self, zone: &str) {
        *self.zone.lock().unwrap() = zone.into();
    }

    /// Sends the `core_config_updated` event to every served connection.
    pub fn push_config_change(&self) {
        self.change.send(()).unwrap();
    }

    pub fn seen_types(&self) -> Vec<String> {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .map(|m| m["type"].as_str().unwrap().into())
            .collect()
    }
}

struct Conn {
    seen: Arc<Mutex<Vec<Value>>>,
    zone: Arc<Mutex<String>>,
    change: broadcast::Receiver<()>,
}

type Ws = tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>;

async fn send(ws: &mut Ws, value: Value) {
    let _ = ws.send(Message::text(value.to_string())).await;
}

async fn receive(ws: &mut Ws, seen: &Mutex<Vec<Value>>) -> Option<Value> {
    while let Some(Ok(message)) = ws.next().await {
        if let Message::Text(text) = message {
            let value: Value = serde_json::from_str(text.as_str()).unwrap();
            seen.lock().unwrap().push(value.clone());
            return Some(value);
        }
    }
    None
}

/// Closes, and reads until the client has too: a dropped socket with unread data resets the connection.
async fn finish(ws: &mut Ws) {
    let _ = ws.close(None).await;
    while let Some(Ok(_)) = ws.next().await {}
}

impl Conn {
    async fn serve(mut self, mut ws: Ws, behaviour: Behaviour) {
        send(&mut ws, fixture("auth_required", 0)).await;
        receive(&mut ws, &self.seen).await;
        if matches!(behaviour, Behaviour::Refuse) {
            send(&mut ws, fixture("auth_invalid", 0)).await;
            return finish(&mut ws).await;
        }
        send(&mut ws, fixture("auth_ok", 0)).await;
        match behaviour {
            Behaviour::SignInThenClose => {
                finish(&mut ws).await;
            }
            Behaviour::Mute => while receive(&mut ws, &self.seen).await.is_some() {},
            _ => self.answer(&mut ws).await,
        }
    }

    async fn answer(&mut self, ws: &mut Ws) {
        loop {
            tokio::select! {
                request = receive(ws, &self.seen) => {
                    let Some(request) = request else { return };
                    let id = request["id"].as_u64().unwrap_or(0);
                    let reply = match request["type"].as_str().unwrap() {
                        "get_config" => {
                            let mut reply = fixture("config_result", id);
                            reply["result"]["time_zone"] = self.zone.lock().unwrap().clone().into();
                            reply
                        }
                        "subscribe_events" => fixture("subscribe_result", id),
                        "ping" => fixture("pong", id),
                        _ => continue,
                    };
                    send(ws, reply).await;
                }
                Ok(()) = self.change.recv() => send(ws, fixture("config_updated_event", 2)).await,
            }
        }
    }
}

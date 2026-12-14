//! A fake Home Assistant that replays `fixtures/ha/*.json`.

#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;

use crate::fixtures::fixture;
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tokio::time::{Instant, sleep_until};
use tokio_tungstenite::tungstenite::Message;

#[derive(Clone, Copy)]
pub enum Behaviour {
    /// Closes before the WebSocket handshake.
    Drop,
    Refuse,
    Serve,
    /// Signs in, then fails every command.
    Fail,
    /// Signs in and takes the entities or the forecast, then closes.
    Lose,
}

pub struct Fake {
    pub url: String,
    pub seen: Arc<Mutex<Vec<Value>>>,
    pub connects: Arc<Mutex<Vec<Instant>>>,
    zone: Arc<Mutex<String>>,
    change: broadcast::Sender<()>,
    /// The fixture answered to a forecast subscription; `forecast_not_found` is an error reply.
    forecast: Arc<Mutex<&'static str>>,
    forecasts: broadcast::Sender<&'static str>,
    /// The weather entity as `subscribe_entities` first sends it; none leaves it out.
    weather: Arc<Mutex<Option<Value>>>,
    entities: broadcast::Sender<Value>,
}

impl Fake {
    /// Connection n gets `script[n]`; the last entry covers the rest.
    pub async fn start(script: Vec<Behaviour>) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fake = Fake {
            url: format!("ws://{}", listener.local_addr().unwrap()),
            seen: Arc::default(),
            connects: Arc::default(),
            zone: Arc::new(Mutex::new("Europe/Berlin".into())),
            change: broadcast::channel(8).0,
            forecast: Arc::new(Mutex::new("forecast_twice_daily")),
            forecasts: broadcast::channel(8).0,
            weather: Arc::default(),
            entities: broadcast::channel(8).0,
        };
        let (seen, connects) = (fake.seen.clone(), fake.connects.clone());
        let (zone, change) = (fake.zone.clone(), fake.change.clone());
        let (forecast, forecasts) = (fake.forecast.clone(), fake.forecasts.clone());
        let (weather, entities) = (fake.weather.clone(), fake.entities.clone());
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
                    forecast: forecast.clone(),
                    forecasts: forecasts.subscribe(),
                    weather: weather.clone(),
                    entities: entities.subscribe(),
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

    pub fn set_time_zone(&self, zone: &str) {
        *self.zone.lock().unwrap() = zone.into();
    }

    /// What the next forecast subscription is answered with.
    pub fn set_forecast(&self, fixture: &'static str) {
        *self.forecast.lock().unwrap() = fixture;
    }

    /// Sends a forecast event to the connections that have subscribed.
    pub fn push_forecast(&self, fixture: &'static str) {
        let _ = self.forecasts.send(fixture);
    }

    /// The weather entity's state in the first entities event: `weather.example`, in the
    /// compressed form, with `updated` as seconds since the epoch.
    pub fn set_weather(&self, state: &str, temperature: Option<f64>, updated: f64) {
        *self.weather.lock().unwrap() = Some(weather_entity(state, temperature, updated));
    }

    /// Sends an entities event (`a`, `c` or `r`) to the connections that have subscribed.
    pub fn push_entities(&self, event: Value) {
        let _ = self.entities.send(event);
    }

    pub fn push_config_change(&self) {
        let _ = self.change.send(());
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
    forecast: Arc<Mutex<&'static str>>,
    forecasts: broadcast::Receiver<&'static str>,
    weather: Arc<Mutex<Option<Value>>>,
    entities: broadcast::Receiver<Value>,
}

/// `weather.example`, as an entities event adds it.
pub fn weather_entity(state: &str, temperature: Option<f64>, updated: f64) -> Value {
    let attributes = match temperature {
        Some(t) => serde_json::json!({ "temperature": t }),
        None => serde_json::json!({}),
    };
    serde_json::json!({ "s": state, "a": attributes, "lc": updated, "lu": updated })
}

/// How long a `Lose` connection serves after its first subscription.
const LOSE_AFTER: std::time::Duration = std::time::Duration::from_millis(500);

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

/// Drains after closing: dropping a socket with unread data resets the connection.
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
        self.answer(&mut ws, behaviour).await;
    }

    async fn answer(&mut self, ws: &mut Ws, behaviour: Behaviour) {
        let mut forecast_id = None;
        let mut entities_id = None;
        let mut close_at = None;
        loop {
            tokio::select! {
                request = receive(ws, &self.seen) => {
                    let Some(request) = request else { return };
                    let id = request["id"].as_u64().unwrap_or(0);
                    if matches!(behaviour, Behaviour::Fail) {
                        send(ws, fixture("error_result", id)).await;
                        continue;
                    }
                    let reply = match request["type"].as_str().unwrap() {
                        "subscribe_entities" => {
                            entities_id = Some(id);
                            send(ws, fixture("subscribe_result", id)).await;
                            let mut added = fixture("entities-added", id);
                            if let Some(w) = self.weather.lock().unwrap().clone() {
                                added["event"]["a"]["weather.example"] = w;
                            }
                            send(ws, added).await;
                            if matches!(behaviour, Behaviour::Lose) {
                                // Lets a test see the entities before the drop.
                                close_at.get_or_insert(Instant::now() + LOSE_AFTER);
                            }
                            continue;
                        }
                        "weather/subscribe_forecast" => {
                            let name = *self.forecast.lock().unwrap();
                            if name == "forecast_not_found" {
                                send(ws, fixture(name, id)).await;
                                continue;
                            }
                            forecast_id = Some(id);
                            send(ws, fixture("subscribe_result", id)).await;
                            send(ws, fixture(name, id)).await;
                            if matches!(behaviour, Behaviour::Lose) {
                                close_at.get_or_insert(Instant::now() + LOSE_AFTER);
                            }
                            continue;
                        }
                        "get_config" => {
                            let mut reply = fixture("config_result", id);
                            reply["result"]["time_zone"] = self.zone.lock().unwrap().clone().into();
                            reply
                        }
                        "subscribe_events" => fixture("subscribe_result", id),
                        "unsubscribe_events" => fixture("subscribe_result", id),
                        "ping" => fixture("pong", id),
                        _ => continue,
                    };
                    send(ws, reply).await;
                }
                Ok(name) = self.forecasts.recv() => {
                    if let Some(id) = forecast_id {
                        send(ws, fixture(name, id)).await;
                    }
                }
                () = async {
                    match close_at {
                        Some(at) => sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                } => return finish(ws).await,
                Ok(event) = self.entities.recv() => {
                    if let Some(id) = entities_id {
                        send(ws, serde_json::json!({"id": id, "type": "event", "event": event})).await;
                    }
                }
                Ok(()) = self.change.recv() => send(ws, fixture("config_updated_event", 2)).await,
            }
        }
    }
}

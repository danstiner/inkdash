//! A fake Home Assistant that replays `fixtures/ha/*.json`.

#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};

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
    /// Signs in and takes the entities, the forecast or a calendar, then closes.
    Lose,
}

/// What the fake answers to a request that returns its answer.
#[derive(Clone)]
pub enum Reply {
    /// A successful `result`.
    Result(Value),
    /// An error with this code.
    Refuse(&'static str),
    /// Nothing.
    Silence,
    /// Closes the connection.
    Close,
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
    /// Hourly forecasts to push; a subscription is answered with `forecast_hourly`.
    hours: broadcast::Sender<&'static str>,
    /// The weather entity's live `last_reported`, when one is set. A template that reads it
    /// renders it; without one the template fails, as for a Home Assistant that has none.
    reported: Arc<Mutex<Option<String>>>,
    /// The `last_reported` a read of every state gives: the one the entity had when a state was
    /// first served. Home Assistant caches a state's JSON, and a report that changes nothing
    /// does not clear it.
    served: Arc<Mutex<Option<String>>>,
    /// Whether a template subscription is refused.
    template_refused: Arc<Mutex<bool>>,
    /// Whether a template's value comes after the entities, as in Home Assistant: the entities
    /// answer at once, and a template renders after its result.
    template_late: Arc<Mutex<bool>>,
    /// Events sent to a template subscription before its value.
    template_first: Arc<Mutex<Vec<Value>>>,
    /// The fixture answered to an entities subscription.
    entities: Arc<Mutex<&'static str>>,
    entity_events: broadcast::Sender<&'static str>,
    /// The fixture answered to a calendar entity's subscription; `calendar_not_found` is an error
    /// reply, and `calendar_silent` is an accepted subscription with no events. An entity not set
    /// here is answered with `calendar_events`.
    calendars: Arc<Mutex<HashMap<String, &'static str>>>,
    calendar_events: broadcast::Sender<(String, &'static str)>,
    /// The answers to requests, by `domain.service` for a service call, else by command type.
    replies: Arc<Mutex<HashMap<String, Reply>>>,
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
            hours: broadcast::channel(8).0,
            reported: Arc::default(),
            served: Arc::default(),
            template_refused: Arc::default(),
            template_late: Arc::default(),
            template_first: Arc::default(),
            entities: Arc::new(Mutex::new("entities-added")),
            entity_events: broadcast::channel(8).0,
            calendars: Arc::default(),
            calendar_events: broadcast::channel(8).0,
            replies: Arc::default(),
        };
        let (seen, connects) = (fake.seen.clone(), fake.connects.clone());
        let (zone, change) = (fake.zone.clone(), fake.change.clone());
        let (forecast, forecasts) = (fake.forecast.clone(), fake.forecasts.clone());
        let hours = fake.hours.clone();
        let (reported, served) = (fake.reported.clone(), fake.served.clone());
        let template_refused = fake.template_refused.clone();
        let (template_late, template_first) =
            (fake.template_late.clone(), fake.template_first.clone());
        let (entities, entity_events) = (fake.entities.clone(), fake.entity_events.clone());
        let (calendars, calendar_events) = (fake.calendars.clone(), fake.calendar_events.clone());
        let replies = fake.replies.clone();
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
                    hours: hours.subscribe(),
                    reported: reported.clone(),
                    served: served.clone(),
                    template_refused: template_refused.clone(),
                    template_late: template_late.clone(),
                    template_first: template_first.clone(),
                    entities: entities.clone(),
                    entity_events: entity_events.subscribe(),
                    calendars: calendars.clone(),
                    calendar_events: calendar_events.subscribe(),
                    replies: replies.clone(),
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

    /// Sends an hourly forecast event to the connections that have subscribed.
    pub fn push_hours(&self, fixture: &'static str) {
        let _ = self.hours.send(fixture);
    }

    /// How many times a forecast of this type was subscribed to.
    pub fn forecasts_asked(&self, forecast_type: &str) -> usize {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .filter(|m| m["type"] == "weather/subscribe_forecast")
            .filter(|m| m["forecast_type"] == forecast_type)
            .count()
    }

    /// Makes this the weather entity's `last_reported` (RFC 3339) from now on.
    pub fn set_reported(&self, at: &str) {
        *self.reported.lock().unwrap() = Some(at.into());
    }

    /// Whether template subscriptions are refused.
    pub fn refuse_templates(&self, refuse: bool) {
        *self.template_refused.lock().unwrap() = refuse;
    }

    /// Whether a template's value is sent after the entities, as Home Assistant does.
    pub fn render_templates_late(&self, late: bool) {
        *self.template_late.lock().unwrap() = late;
    }

    /// Sends this fixture to every template subscription before its value.
    pub fn send_before_template_values(&self, fixture_name: &str) {
        let first = fixture(fixture_name, 0);
        *self.template_first.lock().unwrap() = vec![first];
    }

    /// What the next entities subscription is answered with.
    pub fn set_entities(&self, fixture: &'static str) {
        *self.entities.lock().unwrap() = fixture;
    }

    /// Sends an entities event to the connections that have subscribed.
    pub fn push_entities(&self, fixture: &'static str) {
        let _ = self.entity_events.send(fixture);
    }

    /// What the next subscription to this calendar entity is answered with.
    pub fn set_calendar(&self, entity: &str, fixture: &'static str) {
        self.calendars
            .lock()
            .unwrap()
            .insert(entity.into(), fixture);
    }

    /// Sends an event to the entity's subscription, if it has one.
    pub fn push_calendar(&self, entity: &str, fixture: &'static str) {
        let _ = self.calendar_events.send((entity.into(), fixture));
    }

    /// Sets the answer to a service call (`domain.service`) or to a command of this type.
    pub fn set_reply(&self, key: &str, reply: Reply) {
        self.replies.lock().unwrap().insert(key.into(), reply);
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
    hours: broadcast::Receiver<&'static str>,
    reported: Arc<Mutex<Option<String>>>,
    served: Arc<Mutex<Option<String>>>,
    template_refused: Arc<Mutex<bool>>,
    template_late: Arc<Mutex<bool>>,
    template_first: Arc<Mutex<Vec<Value>>>,
    entities: Arc<Mutex<&'static str>>,
    entity_events: broadcast::Receiver<&'static str>,
    calendars: Arc<Mutex<HashMap<String, &'static str>>>,
    calendar_events: broadcast::Receiver<(String, &'static str)>,
    replies: Arc<Mutex<HashMap<String, Reply>>>,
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
        let mut hours_id = None;
        let mut entities_id = None;
        // Template values held back until the entities have been sent.
        let mut held_values: Vec<Value> = Vec::new();
        // The calendar entities with a subscription, and its id.
        let mut calendar_ids: HashMap<String, u64> = HashMap::new();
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
                            send(ws, fixture("subscribe_result", id)).await;
                            entities_id = Some(id);
                            let name = *self.entities.lock().unwrap();
                            send(ws, fixture(name, id)).await;
                            for value in held_values.drain(..) {
                                send(ws, value).await;
                            }
                            if matches!(behaviour, Behaviour::Lose) {
                                // Lets a test see the entities before the drop.
                                close_at.get_or_insert(Instant::now() + LOSE_AFTER);
                            }
                            continue;
                        }
                        "weather/subscribe_forecast" if request["forecast_type"] == "hourly" => {
                            hours_id = Some(id);
                            send(ws, fixture("subscribe_result", id)).await;
                            send(ws, fixture("forecast_hourly", id)).await;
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
                        "calendar/event/subscribe" => {
                            let entity = request["entity_id"].as_str().unwrap().to_string();
                            let name = self.calendars.lock().unwrap().get(&entity).copied();
                            let name = name.unwrap_or("calendar_events");
                            if name == "calendar_not_found" {
                                send(ws, fixture(name, id)).await;
                                continue;
                            }
                            calendar_ids.insert(entity, id);
                            send(ws, fixture("subscribe_result", id)).await;
                            // A calendar that is accepted and says nothing.
                            if name != "calendar_silent" {
                                send(ws, fixture(name, id)).await;
                            }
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
                        "get_states" => {
                            let mut reply = fixture("states_reported", id);
                            let reported = self.reported.lock().unwrap().clone();
                            let served = self.served.lock().unwrap().get_or_insert(
                                reported.unwrap_or_else(|| "2026-12-12T14:40:00.250000+00:00".into()),
                            ).clone();
                            for state in reply["result"].as_array_mut().into_iter().flatten() {
                                if state["entity_id"] == "weather.example" {
                                    state["last_reported"] = served.clone().into();
                                }
                            }
                            reply
                        }
                        "render_template" => {
                            if *self.template_refused.lock().unwrap() {
                                send(ws, fixture("error_result", id)).await;
                                continue;
                            }
                            send(ws, fixture("subscribe_result", id)).await;
                            let event = match self.reported.lock().unwrap().clone() {
                                Some(at) => json!({"result": at, "listeners": {}}),
                                None => json!({"error": "no last_reported", "level": "ERROR"}),
                            };
                            let value = json!({"id": id, "type": "event", "event": event});
                            let first = self.template_first.lock().unwrap().clone();
                            let late = *self.template_late.lock().unwrap() && entities_id.is_none();
                            for mut warning in first {
                                warning["id"] = id.into();
                                if late {
                                    held_values.push(warning);
                                } else {
                                    send(ws, warning).await;
                                }
                            }
                            if late {
                                held_values.push(value);
                            } else {
                                send(ws, value).await;
                            }
                            continue;
                        }
                        "subscribe_events" => fixture("subscribe_result", id),
                        "unsubscribe_events" => {
                            let ended = request["subscription"].as_u64();
                            calendar_ids.retain(|_, id| Some(*id) != ended);
                            fixture("subscribe_result", id)
                        }
                        "ping" => fixture("pong", id),
                        kind @ ("call_service" | "config_entries/get") => {
                            let key = match kind {
                                "call_service" => format!(
                                    "{}.{}",
                                    request["domain"].as_str().unwrap(),
                                    request["service"].as_str().unwrap()
                                ),
                                other => other.into(),
                            };
                            let reply = self.replies.lock().unwrap().get(&key).cloned();
                            match reply {
                                Some(Reply::Result(result)) => json!(
                                    {"id": id, "type": "result", "success": true, "result": result}
                                ),
                                Some(Reply::Refuse(code)) => json!({
                                    "id": id, "type": "result", "success": false,
                                    "error": {"code": code, "message": "invented"}
                                }),
                                Some(Reply::Close) => return finish(ws).await,
                                Some(Reply::Silence) => continue,
                                // A service call with no reply set succeeds, as the
                                // calendars' update does.
                                None if kind == "call_service" => {
                                    fixture("subscribe_result", id)
                                }
                                None => continue,
                            }
                        }
                        _ => continue,
                    };
                    send(ws, reply).await;
                }
                Ok(name) = self.entity_events.recv() => {
                    if let Some(id) = entities_id {
                        send(ws, fixture(name, id)).await;
                    }
                }
                Ok((entity, name)) = self.calendar_events.recv() => {
                    if let Some(id) = calendar_ids.get(&entity) {
                        send(ws, fixture(name, *id)).await;
                    }
                }
                Ok(name) = self.forecasts.recv() => {
                    if let Some(id) = forecast_id {
                        send(ws, fixture(name, id)).await;
                    }
                }
                Ok(name) = self.hours.recv() => {
                    if let Some(id) = hours_id {
                        send(ws, fixture(name, id)).await;
                    }
                }
                () = async {
                    match close_at {
                        Some(at) => sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                } => return finish(ws).await,
                Ok(()) = self.change.recv() => send(ws, fixture("config_updated_event", 2)).await,
            }
        }
    }
}

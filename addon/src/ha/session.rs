//! The conversation with Home Assistant, with no socket in it: text in, text and events out.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use protocol::Secret;
use serde_json::{Value, json};

use super::states::EntityId;

/// How long a command, or the sign-in, may go unanswered.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(30);
/// How often a ping goes out.
pub const PING_EVERY: Duration = Duration::from_secs(30);
const PINGS_UNANSWERED: usize = 2;

/// Why the conversation ends.
#[derive(Debug, PartialEq)]
pub enum Fail {
    /// Home Assistant refused the token: retrying cannot help.
    Refused,
    /// Anything else; the connection is closed and tried again.
    Broken(String),
}

#[derive(Debug, PartialEq)]
pub enum Event {
    SignedIn,
    TimeZone(String),
    /// The `event` of a `subscribe_entities` message.
    Entities(Value),
    /// The `forecast` of a forecast event: a list, or `null` when there is none.
    Forecast(Value),
    /// Home Assistant refused the forecast subscription, with its error code. The connection
    /// stays up: the entity may be missing, or may not give twice-daily forecasts.
    ForecastRefused(String),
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
    Forecast,
    Ping,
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
    stage: Stage,
    next_id: u64,
    pending: HashMap<u64, (Kind, Instant)>,
    sign_in_by: Instant,
    ping_at: Instant,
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
            stage: Stage::AwaitRequired,
            next_id: 1,
            pending: HashMap::new(),
            sign_in_by: now + ANSWER_WITHIN,
            ping_at: now + PING_EVERY,
        }
    }

    /// Also subscribes to the twice-daily forecast of a weather entity.
    pub fn with_forecast(mut self, entity: &'a str) -> Self {
        self.forecast = Some(entity);
        self
    }

    /// When `tick` next has something to do.
    pub fn deadline(&self) -> Instant {
        if !matches!(self.stage, Stage::SignedIn) {
            return self.sign_in_by;
        }
        let late = self
            .pending
            .values()
            .filter(|(kind, _)| *kind != Kind::Ping)
            .map(|(_, sent)| *sent + ANSWER_WITHIN)
            .min();
        late.map_or(self.ping_at, |late| late.min(self.ping_at))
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
        if self
            .pending
            .values()
            .any(|(kind, sent)| *kind != Kind::Ping && now >= *sent + ANSWER_WITHIN)
        {
            return broken("a command went unanswered for 30 s");
        }
        if now >= self.ping_at {
            let unanswered = self.pending.values().filter(|(k, _)| *k == Kind::Ping);
            if unanswered.count() >= PINGS_UNANSWERED {
                return broken("two pings went unanswered");
            }
            step.send
                .push(self.command(Kind::Ping, "ping", json!({}), now));
            self.ping_at = now + PING_EVERY;
        }
        Ok(step)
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
                if let Some(entity) = self.forecast {
                    self.forecast_id = Some(self.next_id);
                    // `twice_daily` is what NWS gives: day and night periods.
                    let forecast = json!({ "entity_id": entity, "forecast_type": "twice_daily" });
                    step.send.push(self.command(
                        Kind::Forecast,
                        "weather/subscribe_forecast",
                        forecast,
                        now,
                    ));
                }
            }
            (Stage::AwaitOk, "auth_invalid") => return Err(Fail::Refused),
            (Stage::SignedIn, "result") => self.result(&message, &mut step)?,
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
                } else if self.forecast_id.is_some() && message["id"].as_u64() == self.forecast_id {
                    step.events
                        .push(Event::Forecast(message["event"]["forecast"].clone()));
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

    fn result(&mut self, message: &Value, step: &mut Step) -> Result<(), Fail> {
        let Some((kind, _)) = message["id"]
            .as_u64()
            .and_then(|id| self.pending.remove(&id))
        else {
            return broken("a result answered nothing");
        };
        if message["success"] != true {
            // Only the code: the message can name an entity.
            let code = error_code(&message["error"]["code"]);
            if kind == Kind::Forecast {
                step.events.push(Event::ForecastRefused(code.into()));
                return Ok(());
            }
            return Err(Fail::Broken(format!(
                "Home Assistant answered a command with an error ({code})"
            )));
        }
        if kind == Kind::Config {
            let Some(zone) = message["result"]["time_zone"].as_str() else {
                return broken("the config has no time_zone");
            };
            step.events.push(Event::TimeZone(zone.into()));
        }
        Ok(())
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

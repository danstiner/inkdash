//! The conversation with Home Assistant, with no socket in it: text in, text and events out.

use std::collections::HashMap;
use std::time::Duration;

use protocol::Secret;
use serde_json::{Value, json};
use tokio::time::Instant;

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
    Ping,
}

enum Stage {
    AwaitRequired,
    AwaitOk,
    SignedIn,
}

pub struct Session<'a> {
    token: &'a Secret,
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
    pub fn new(token: &'a Secret, now: Instant) -> Self {
        Self {
            token,
            stage: Stage::AwaitRequired,
            next_id: 1,
            pending: HashMap::new(),
            sign_in_by: now + ANSWER_WITHIN,
            ping_at: now + PING_EVERY,
        }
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
                if message["event"]["event_type"] == "core_config_updated" {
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
            let why = message["error"]["message"].as_str().unwrap_or("no message");
            return Err(Fail::Broken(format!(
                "Home Assistant answered with an error: {why}"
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

//! Requests to Home Assistant that return their answer to the caller.

use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, timeout_at};

pub use super::session::CallError;
use super::session::FAR_OFF;

/// How many requests may wait for a connection; a caller that finds it full waits too.
const QUEUE: usize = 16;

/// The caller's end: asks Home Assistant and waits for the answer. Cloning shares the
/// connection.
#[derive(Clone)]
pub struct Client {
    calls: mpsc::Sender<Call>,
}

/// A request on its way to the connection.
pub struct Call {
    pub(super) kind: String,
    pub(super) extra: Value,
    pub(super) due: Instant,
    pub(super) reply: oneshot::Sender<Result<Value, CallError>>,
}

/// A client, and the end `ha::run` takes to serve it.
pub fn channel() -> (Client, mpsc::Receiver<Call>) {
    let (calls, queue) = mpsc::channel(QUEUE);
    (Client { calls }, queue)
}

impl Client {
    /// Calls a service and returns its `response`. A request made while the connection is down
    /// waits for the next one, within `within`. One that was sent when the connection ended is
    /// `Lost` and is not made again: a service may have been carried out.
    pub async fn call_service(
        &self,
        domain: &str,
        service: &str,
        data: Value,
        within: Duration,
    ) -> Result<Value, CallError> {
        let extra = json!({
            "domain": domain,
            "service": service,
            "service_data": data,
            "return_response": true,
        });
        let result = self.request("call_service", extra, within).await?;
        result.get("response").cloned().ok_or(CallError::Odd)
    }

    /// The id of the first loaded config entry of an integration, `None` when it has none.
    pub async fn config_entry(
        &self,
        domain: &str,
        within: Duration,
    ) -> Result<Option<String>, CallError> {
        let extra = json!({ "domain": domain });
        let entries = self.request("config_entries/get", extra, within).await?;
        loaded_entry(&entries).map_err(|()| CallError::Odd)
    }

    /// Sends a command of this `kind` with `extra` as its other fields, and returns its
    /// `result`.
    pub async fn request(
        &self,
        kind: &str,
        extra: Value,
        within: Duration,
    ) -> Result<Value, CallError> {
        let due = Instant::now()
            .checked_add(within)
            .unwrap_or_else(|| Instant::now() + FAR_OFF);
        let (reply, answer) = oneshot::channel();
        let call = Call {
            kind: kind.into(),
            extra,
            due,
            reply,
        };
        timeout_at(due, self.calls.send(call))
            .await
            .map_err(|_| CallError::TimedOut)?
            .map_err(|_| CallError::Closed)?;
        match timeout_at(due, answer).await {
            Ok(Ok(outcome)) => outcome,
            // The connection dropped the reply with its other open requests.
            Ok(Err(_)) => Err(CallError::Lost),
            Err(_) => Err(CallError::TimedOut),
        }
    }
}

/// The `entry_id` of the first entry in the list that is loaded: an entry that failed to set
/// up, or was disabled, has none to use. `Err` when the list is not one.
fn loaded_entry(entries: &Value) -> Result<Option<String>, ()> {
    let entries = entries.as_array().ok_or(())?;
    let loaded = entries.iter().find(|e| e["state"] == "loaded");
    match loaded {
        None => Ok(None),
        Some(entry) => entry["entry_id"]
            .as_str()
            .map(|id| Some(id.into()))
            .ok_or(()),
    }
}

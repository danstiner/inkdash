//! Requests to Home Assistant that return their answer to the caller.

use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;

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
    pub(super) reply: oneshot::Sender<Result<Value, CallError>>,
}

/// Why a request has no answer.
#[derive(Clone, Debug, PartialEq)]
pub enum CallError {
    /// Home Assistant refused it, with its error code.
    Refused(String),
    /// No answer came in time. A request that was sent may still be carried out.
    TimedOut,
    /// The connection ended first; a request that was sent may have been carried out.
    Lost,
    /// Home Assistant answered, but not in the shape the request expects.
    Odd,
}

/// A client, and the end `ha::run` takes to serve it.
pub fn channel() -> (Client, mpsc::Receiver<Call>) {
    let (calls, queue) = mpsc::channel(QUEUE);
    (Client { calls }, queue)
}

impl Client {
    /// Calls a service and returns its `response`.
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
        let mut result = self.request("call_service", extra, within).await?;
        match result["response"].take() {
            Value::Null => Err(CallError::Odd),
            response => Ok(response),
        }
    }

    /// Calls a service that returns nothing: Home Assistant refuses to be asked for the
    /// response of one.
    pub async fn perform(
        &self,
        domain: &str,
        service: &str,
        data: Value,
        within: Duration,
    ) -> Result<(), CallError> {
        let extra = json!({ "domain": domain, "service": service, "service_data": data });
        self.request("call_service", extra, within).await.map(drop)
    }

    /// The id of the first loaded config entry of an integration, `None` when it has none: an
    /// entry that failed to set up, or was disabled, is not one to use.
    pub async fn config_entry(
        &self,
        domain: &str,
        within: Duration,
    ) -> Result<Option<String>, CallError> {
        let extra = json!({ "domain": domain });
        let entries = self.request("config_entries/get", extra, within).await?;
        let entries = entries.as_array().ok_or(CallError::Odd)?;
        let Some(entry) = entries.iter().find(|e| e["state"] == "loaded") else {
            return Ok(None);
        };
        let id = entry["entry_id"].as_str().ok_or(CallError::Odd)?;
        Ok(Some(id.into()))
    }

    /// Sends a command of this `kind` with `extra` as its other fields, and returns its
    /// `result`. One made while the connection is down waits for the next, and is not sent
    /// once `within` has passed. One that was sent is not made again.
    async fn request(
        &self,
        kind: &str,
        extra: Value,
        within: Duration,
    ) -> Result<Value, CallError> {
        let (reply, answer) = oneshot::channel();
        let call = Call {
            kind: kind.into(),
            extra,
            reply,
        };
        let answered = async {
            self.calls.send(call).await.map_err(|_| CallError::Lost)?;
            // The connection drops the reply with its other open requests.
            answer.await.map_err(|_| CallError::Lost)?
        };
        timeout(within, answered)
            .await
            .unwrap_or(Err(CallError::TimedOut))
    }
}

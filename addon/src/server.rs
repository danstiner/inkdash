//! The device's WebSocket endpoint, `/live`.
//!
//! The token, the host and the peer address never reach this module's logs or errors; a device
//! is logged by the `device` of its hello. tungstenite traces the upgrade request, token
//! included, so the add-on's release log cap keeps trace out.

use std::hint::black_box;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use protocol::{Hello, Secret};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::time::{Instant, timeout};
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::{self, StatusCode};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

const PATH: &str = "/live";
/// Refused tokens are logged at most this often, with how many there were.
const REFUSALS_LOGGED_EVERY: Duration = Duration::from_secs(60);
/// What the device may send: pings and the like.
const MAX_INCOMING: usize = 4 * 1024;
// The upgrade request is bounded by tungstenite itself: 124 headers, 64 KiB and 512 reads
// (0.30.0, `handshake`), so only its time needs a limit here.

#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// A `Heartbeat` and a WebSocket ping go out this often.
    pub heartbeat_every: Duration,
    /// A connection on which nothing arrives for this long is closed. Any frame counts,
    /// pongs and the device's own pings included.
    pub quiet_limit: Duration,
    /// The whole upgrade, from accept to the answer, gets this long, so idle half-open
    /// connections cannot hold the connection slots.
    pub upgrade_within: Duration,
}

/// Whether `given` is `expected`, taking the same time wherever they differ, so the time
/// taken does not tell a guess how much of it was right.
/// An empty `expected` matches nothing: a missing option must not let anyone in.
pub fn token_matches(expected: &Secret, given: &Secret) -> bool {
    let (a, b) = (expected.expose().as_bytes(), given.expose().as_bytes());
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        let x = usize::from(a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0));
        diff = black_box(diff | x);
    }
    !a.is_empty() && black_box(diff) == 0
}

/// The token of an `Authorization: Bearer <token>` header; the scheme ignores case.
fn bearer_token(headers: &http::HeaderMap) -> Option<Secret> {
    headers
        .get(http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| Secret::new(token))
}

/// Refused tokens since the last log line, and the last period logged. Periods are
/// [`REFUSALS_LOGGED_EVERY`] long, counted from 1 at server start, so 0 means none yet; a line
/// is logged once per period. Nothing names the client. Atomics, not a lock: a race can only
/// merge two counts into one line.
#[derive(Default)]
struct Refusals {
    count: AtomicU32,
    logged: AtomicU64,
}

/// The period, counted from 1, that `elapsed` since the server started falls in.
fn period_at(elapsed: Duration) -> u64 {
    (elapsed.as_millis() / REFUSALS_LOGGED_EVERY.as_millis()) as u64 + 1
}

/// Whether `period` has not been logged yet; records it when so. Exactly one caller wins a period.
fn log_due(logged: &AtomicU64, period: u64) -> bool {
    logged.fetch_max(period, Relaxed) < period
}

/// Everything a connection needs, shared among connections.
pub struct Server<A> {
    allow: A,
    timing: Timing,
    started: Instant,
    refusals: Refusals,
}

impl<A: Fn(&Hello, &Secret) -> bool> Server<A> {
    pub fn new(allow: A, timing: Timing) -> Self {
        Server {
            allow,
            timing,
            started: Instant::now(),
            refusals: Refusals::default(),
        }
    }

    /// The security check is `authorize`, in the upgrade; nothing reaches a socket without it.
    pub async fn handle<S: AsyncRead + AsyncWrite + Unpin>(&self, stream: S) {
        let mut hello = None;
        let callback =
            |request: &Request, response: Response| self.check(request, response, &mut hello);
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_INCOMING))
            .max_frame_size(Some(MAX_INCOMING));
        let upgrade =
            tokio_tungstenite::accept_hdr_async_with_config(stream, callback, Some(config));
        let upgrade = timeout(self.timing.upgrade_within, upgrade).await;
        // Dropping the socket closes it.
        if let (Ok(Ok(_ws)), Some(hello)) = (upgrade, hello) {
            log::debug!("server: {} connected", hello.device);
        }
    }

    /// The upgrade's rules: the path, then the hello, then [`Self::authorize`].
    fn check(
        &self,
        request: &Request,
        response: Response,
        hello: &mut Option<Hello>,
    ) -> Result<Response, ErrorResponse> {
        let reply = |status: StatusCode| -> ErrorResponse {
            http::Response::builder()
                .status(status)
                .body(None)
                .expect("a status makes a response")
        };
        if request.uri().path() != PATH {
            return Err(reply(StatusCode::NOT_FOUND));
        }
        let headers = request.headers();
        let found = Hello::from_headers(|name| headers.get(name).and_then(|v| v.to_str().ok()))
            .ok_or_else(|| reply(StatusCode::BAD_REQUEST))?;
        if !self.authorize(&found, headers) {
            self.refused();
            return Err(reply(StatusCode::UNAUTHORIZED));
        }
        *hello = Some(found);
        Ok(response)
    }

    /// The token check, and the only one: whether the request's bearer token lets this device
    /// in. `allow` compares in constant time, and a missing or malformed header is refused.
    fn authorize(&self, hello: &Hello, headers: &http::HeaderMap) -> bool {
        bearer_token(headers).is_some_and(|token| (self.allow)(hello, &token))
    }

    /// Logs refused tokens, at most once a minute, so repeated failures show without naming
    /// the client or flooding the log.
    fn refused(&self) {
        let r = &self.refusals;
        r.count.fetch_add(1, Relaxed);
        if log_due(&r.logged, period_at(self.started.elapsed())) {
            log::warn!(
                "server: {} wrong token(s) refused",
                r.count.swap(0, Relaxed)
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_log_per_period() {
        let logged = AtomicU64::new(0);
        let at = |secs| log_due(&logged, period_at(Duration::from_secs(secs)));
        assert!(at(0), "the first refusal ever logs");
        assert!(!at(0));
        assert!(!at(1));
        assert!(!at(59), "several refusals in one period log once");
        assert!(at(60));
        assert!(!at(119));
        assert!(at(120));
        assert!(at(3600), "skipped periods don't block the next");
        assert!(!at(3601));
    }

    #[test]
    fn a_late_straggler_does_not_log_again() {
        let logged = AtomicU64::new(0);
        assert!(log_due(&logged, period_at(Duration::from_secs(70))));
        assert!(!log_due(&logged, period_at(Duration::from_secs(10))));
    }
}

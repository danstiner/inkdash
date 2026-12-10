//! The device's WebSocket endpoint, `/live`.
//!
//! The token, the host and the peer address never reach this module's logs or errors; a device
//! is logged by the `device` of its hello. tungstenite traces the upgrade request, token
//! included, so the add-on's release log cap keeps trace out.

use std::collections::HashMap;
use std::hint::black_box;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::Mutex;
use std::time::Duration;

use protocol::{Hello, Secret};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::time::{Instant, timeout};
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::{self, StatusCode};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

const PATH: &str = "/live";
const MAX_FAILURES: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(60);
const TRACKED: usize = 256;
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

/// One IPv4 address, or one IPv6 /64: a host owns its whole /64, so changing the low half
/// must not escape the lockout.
fn lockout_key(peer: IpAddr) -> IpAddr {
    match peer.to_canonical() {
        IpAddr::V6(v6) => IpAddr::V6(Ipv6Addr::from(u128::from(v6) & (!0u128 << 64))),
        v4 => v4,
    }
}

/// Failed tokens per address: five within a minute lock the address out for a minute.
/// At the cap the oldest entry is evicted, so a new address is always tracked and a flood of
/// addresses cannot lock the real device out.
#[derive(Default)]
struct Lockout(HashMap<IpAddr, Failures>);

struct Failures {
    count: u32,
    first: Instant,
    last: Instant,
}

impl Lockout {
    fn locked(&self, peer: IpAddr, now: Instant) -> bool {
        self.0
            .get(&lockout_key(peer))
            .is_some_and(|f| f.count >= MAX_FAILURES && now < f.last + LOCKOUT)
    }

    fn failed(&mut self, peer: IpAddr, now: Instant) {
        let peer = lockout_key(peer);
        if self.0.len() >= TRACKED && !self.0.contains_key(&peer) {
            self.0.retain(|_, f| now < f.last + LOCKOUT);
        }
        if self.0.len() >= TRACKED && !self.0.contains_key(&peer) {
            let oldest = self.0.iter().min_by_key(|(_, f)| f.last).map(|(k, _)| *k);
            if let Some(oldest) = oldest {
                self.0.remove(&oldest);
            }
        }
        let f = self.0.entry(peer).or_insert(Failures {
            count: 0,
            first: now,
            last: now,
        });
        let over = if f.count >= MAX_FAILURES {
            now >= f.last + LOCKOUT
        } else {
            now >= f.first + LOCKOUT
        };
        if over {
            f.count = 0;
            f.first = now;
        }
        f.count += 1;
        f.last = now;
    }
}

/// Everything a connection needs, shared among connections.
pub struct Server<A> {
    allow: A,
    timing: Timing,
    lockout: Mutex<Lockout>,
}

impl<A: Fn(&Hello, &Secret) -> bool> Server<A> {
    pub fn new(allow: A, timing: Timing) -> Self {
        Server {
            allow,
            timing,
            lockout: Mutex::new(Lockout::default()),
        }
    }

    /// `peer` only keys the lockout. The security checks are the lockout here, before anything
    /// is read, and [`Self::authorize`] in the upgrade; a refusal there is counted below.
    pub async fn handle<S: AsyncRead + AsyncWrite + Unpin>(&self, stream: S, peer: IpAddr) {
        // Security: a locked-out address is dropped unanswered.
        if self.lockout.lock().unwrap().locked(peer, Instant::now()) {
            return;
        }
        let mut hello = None;
        let mut refused = false;
        let callback = |request: &Request, response: Response| {
            self.check(request, response, &mut hello, &mut refused)
        };
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_INCOMING))
            .max_frame_size(Some(MAX_INCOMING));
        let upgrade =
            tokio_tungstenite::accept_hdr_async_with_config(stream, callback, Some(config));
        let upgrade = timeout(self.timing.upgrade_within, upgrade).await;
        // Security: only a refused token counts toward the lockout.
        if refused {
            self.lockout.lock().unwrap().failed(peer, Instant::now());
        }
        // Dropping the socket closes it.
        if let (Ok(Ok(_ws)), Some(hello)) = (upgrade, hello) {
            log::debug!("server: {} connected", hello.device);
        }
    }

    /// The upgrade's rules: the path, then the hello, then [`Self::authorize`]. Only its
    /// refusal counts toward the lockout: the other answers test no token.
    fn check(
        &self,
        request: &Request,
        response: Response,
        hello: &mut Option<Hello>,
        refused: &mut bool,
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
            *refused = true;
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
}

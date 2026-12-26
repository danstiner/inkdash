use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use protocol::{
    ADDON_HEADER, Build, CURRENT, FromDevice, Hello, Offer, Outcome, Reason, Report, Secret,
    Verdict, encode_into,
};
use tungstenite::handshake::client::{ClientHandshake, generate_key};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Bytes, Error, HandshakeError, Message, WebSocket, http};

use crate::logs::{Feed, Logs};
use crate::pull::{Heard, Lost, Pace, Peer, Pulled, Target, pull};
use crate::report::REPORT_BYTES;
use crate::start::{Facts, may_start};
use crate::{Change, Link, Requests};

/// What the firmware gives a session for taking offered images.
pub trait Updates {
    type Target: Target;

    /// The facts that bear on starting, asked on each pass while an offer stands.
    fn facts(&mut self) -> Facts;

    /// Where the offered image goes, and what shows a download, asked once per pull.
    fn parts(&mut self) -> Parts<'_, Self::Target>;

    /// An image was written and its `Outcome` has been sent and flushed, or the flush failed
    /// (the add-on then sees the link close instead). Nothing else is left to do for the
    /// session: the firmware restarts here.
    fn written(&mut self) {}

    /// The target asked for a restart to take the image it was offered (`Begin::Restart`): the
    /// device restarts. It does not return on a device; the link is gone with it.
    fn restart(&mut self);

    /// A pull ended, however it did, and before `written` or `restart`.
    fn ended(&mut self, _pulled: &Pulled) {}
}

/// What `Updates::parts` lends for one pull.
pub struct Parts<'a, T> {
    pub target: &'a mut T,
    /// `None` shows nothing.
    pub tray: Option<&'a mut dyn Tray>,
}

/// What shows that a download is under way.
pub trait Tray {
    /// A download has begun (`true`): the target took the offer. It ends (`false`) with any
    /// verdict but `Written`, which leaves it on for the restart that follows.
    fn updating(&mut self, on: bool);
}

/// A device that takes no updates: a standing offer waits for ever.
pub struct Idle;

/// Never written to: `Idle` never starts.
impl Target for Idle {
    fn begin(&mut self, _: &Offer) -> Result<(), crate::Begin> {
        Err(crate::Begin::Refused(Reason::Unsupported))
    }

    fn write(&mut self, _: u32, _: &[u8]) -> Result<(), crate::Fault> {
        Err(crate::Fault::Flash)
    }

    fn finish(&mut self) -> Result<(), crate::Fault> {
        Err(crate::Fault::Flash)
    }

    fn abort(&mut self) {}
}

impl Updates for Idle {
    type Target = Idle;

    /// Never asked: `Idle`'s target never asks for one.
    fn restart(&mut self) {}

    fn facts(&mut self) -> Facts {
        Facts {
            pending: true,
            plugged_in: false,
        }
    }

    fn parts(&mut self) -> Parts<'_, Idle> {
        Parts {
            target: self,
            tray: None,
        }
    }
}

/// The Wi-Fi network the device joins.
pub struct Wifi {
    pub name: Secret,
    pub password: Secret,
}

/// `Debug` shows neither the host nor the token.
pub struct Settings {
    pub host: String,
    pub port: u16,
    pub token: Secret,
    /// A pinned certificate.
    pub pin: Option<Vec<u8>>,
    pub device: String,
    pub firmware: String,
}

impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Settings")
            .field("device", &self.device)
            .field("firmware", &self.firmware)
            .finish_non_exhaustive()
    }
}

/// What NVS held: either group may be there without the other.
#[derive(Debug, Default)]
pub struct Stored {
    pub wifi: Option<Wifi>,
    pub addon: Option<Settings>,
}

impl Stored {
    /// Only when both groups are there.
    pub fn is_set_up(&self) -> bool {
        self.wifi.is_some() && self.addon.is_some()
    }
}

impl std::fmt::Debug for Wifi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Wifi").finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// Per address, and again for the upgrade, give or take one read.
    pub connect: Duration,
    /// A read gives up after this, so the rules' `tick` runs.
    pub read: Duration,
    /// With nothing heard for this long, the device pings.
    pub ping_every: Duration,
    /// The session ends when nothing at all arrives this long after a ping.
    pub pong_within: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            connect: Duration::from_secs(10),
            read: Duration::from_secs(5),
            ping_every: Duration::from_secs(150),
            pong_within: Duration::from_secs(30),
        }
    }
}

/// `Refused` is a 401; anything else is `Closed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Closed,
    Refused,
}

const BUFFER: usize = 4 * 1024;
const MAX_MESSAGE: usize = 256 * 1024;

/// `Unsupported` with a pin: a pinned device does not speak plain.
pub fn plain(settings: &Settings, timing: &Timing) -> io::Result<TcpStream> {
    if settings.pin.is_some() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let mut last = io::Error::from(io::ErrorKind::NotFound);
    for addr in (settings.host.as_str(), settings.port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, timing.connect) {
            Ok(stream) => {
                stream.set_read_timeout(Some(timing.read))?;
                stream.set_write_timeout(Some(timing.connect))?;
                stream.set_nodelay(true)?;
                return Ok(stream);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn request(settings: &Settings) -> Result<http::Request<()>, Error> {
    let hello = Hello {
        protocol: CURRENT,
        device: settings.device.clone(),
        firmware: settings.firmware.clone(),
    };
    let mut builder = http::Request::builder()
        // The full URI: tungstenite's scheme check rejects a bare path.
        .uri(format!("ws://{}:{}/live", settings.host, settings.port))
        .header("Host", format!("{}:{}", settings.host, settings.port))
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", generate_key())
        .header(
            "Authorization",
            format!("Bearer {}", settings.token.expose()),
        );
    for (name, value) in hello.headers() {
        builder = builder.header(name, value);
    }
    Ok(builder.body(())?)
}

/// The line for a finished handshake: the first one counts from the link thread's start, later
/// ones from the connection attempt. An add-on that named no build shows as `unknown`.
pub fn connected_line(first: bool, took: Duration, addon: Build) -> String {
    let what = if first {
        "connected"
    } else {
        "connected again"
    };
    let addon = if addon.is_empty() {
        "unknown"
    } else {
        addon.as_str()
    };
    format!("{what} in {} ms, add-on {addon}", took.as_millis())
}

/// The build the response names, cut with a warning when it is too long; empty when it names
/// none.
fn addon_build(headers: &http::HeaderMap) -> Build {
    let Some(text) = headers.get(ADDON_HEADER).and_then(|v| v.to_str().ok()) else {
        return Build::new("").0;
    };
    let (build, cut) = Build::new(text);
    if cut {
        log::warn!(
            "the add-on's build is longer than {} bytes, cut to {build}",
            protocol::BUILD_MAX
        );
    }
    build
}

fn timed_out(e: &Error) -> bool {
    matches!(e, Error::Io(io) if matches!(io.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut))
}

/// The stream's reads must time out after `timing.read`, as `plain`'s do. Any frame counts
/// as the add-on being alive. `report` is sent right after the upgrade. `changed` is asked on
/// each pass of the read loop and answers `Some` only when a fact may have changed; that report
/// is sent if it differs from the last one sent.
///
/// A `Refresh` goes out for each ask made on the link's handle (`Link::with_refresh`).
///
/// The requests made in the link's table (`Link::with_requests`) are written one at a time, the
/// next once the one before has ended, between a pull's chunks too. One in flight when the session
/// ends has ended with it, and is not written again.
///
/// An `Offer` stands until its `Outcome` or the close. On each pass `updates` is asked for the
/// facts, and when `may_start` allows, the session pulls the image into `updates.target()`.
/// A pull holds the loop, so the next pass waits for it; state frames that arrive between
/// chunks go through the same `link` and `sink`, so the dashboard keeps updating. A second
/// `Offer` while one stands, waiting or mid-pull, fails the first with `Protocol` and drops both.
///
/// `logs` sends the device's log lines from its source, one batch in flight at a time, as its
/// mode says and never during a pull. Each connection starts from the first line the add-on has
/// not acknowledged.
#[allow(
    clippy::too_many_arguments,
    reason = "each one is a different thing the session needs"
)]
pub fn session<S: Read + Write>(
    stream: S,
    settings: &Settings,
    timing: &Timing,
    report: Option<Report>,
    changed: &mut impl FnMut() -> Option<Report>,
    updates: &mut impl Updates,
    logs: &mut Feed<impl Logs>,
    link: &mut Link,
    sink: &mut impl FnMut(Change, &Link),
) -> End {
    let end = run_session(
        stream, settings, timing, report, changed, updates, logs, link, sink,
    );
    if link.requests().is_some_and(|r| r.closed()) {
        sink(Change::Answer, link);
    }
    match end {
        End::Closed => link.closed(Instant::now()),
        End::Refused => link.refused(Instant::now()),
    }
    end
}

#[allow(
    clippy::too_many_arguments,
    reason = "each one is a different thing the session needs"
)]
fn run_session<S: Read + Write>(
    stream: S,
    settings: &Settings,
    timing: &Timing,
    report: Option<Report>,
    changed: &mut impl FnMut() -> Option<Report>,
    updates: &mut impl Updates,
    logs: &mut Feed<impl Logs>,
    link: &mut Link,
    sink: &mut impl FnMut(Change, &Link),
) -> End {
    let request = match request(settings) {
        Ok(request) => request,
        Err(e) => {
            // The error names the cause only, never the header value or the host.
            log::warn!("the upgrade request cannot be built: {e}");
            return End::Closed;
        }
    };
    let config = WebSocketConfig::default()
        .read_buffer_size(BUFFER)
        .write_buffer_size(BUFFER)
        .max_message_size(Some(MAX_MESSAGE))
        .max_frame_size(Some(MAX_MESSAGE));
    let deadline = Instant::now() + timing.connect;
    let Ok(mid) = ClientHandshake::start(stream, request, Some(config)) else {
        link.handshake_failed(
            format_args!("the handshake could not start"),
            Instant::now(),
        );
        return End::Closed;
    };
    // A `TimedOut` is not retried: tungstenite resumes only after `WouldBlock`.
    let mut attempt = mid.handshake();
    let (mut ws, response) = loop {
        match attempt {
            Ok(done) => break done,
            Err(HandshakeError::Interrupted(mid)) if Instant::now() < deadline => {
                attempt = mid.handshake();
            }
            Err(HandshakeError::Failure(Error::Http(response)))
                if response.status() == http::StatusCode::UNAUTHORIZED =>
            {
                return End::Refused;
            }
            Err(HandshakeError::Failure(Error::Http(response))) => {
                // The status only: the response's body and headers are the add-on's own.
                link.handshake_failed(
                    format_args!(
                        "the add-on answered the handshake with {}",
                        response.status()
                    ),
                    Instant::now(),
                );
                return End::Closed;
            }
            Err(_) => {
                link.handshake_failed(format_args!("the handshake did not finish"), Instant::now());
                return End::Closed;
            }
        }
    };
    let opened = Instant::now();
    link.connected(addon_build(response.headers()));
    sink(Change::Connected, link);
    let closed = |why: &str| {
        log::info!("closed after {} ms: {why}", opened.elapsed().as_millis());
        End::Closed
    };
    if let Some(report) = report
        && !send_report(&mut ws, report)
    {
        return closed("the report could not be sent");
    }
    let mut sent = report;
    let mut last_heard = opened;
    let mut pinged: Option<Instant> = None;
    logs.begin();
    loop {
        // Before the read: the pass a response ends leads here, and so does a read the UI woke.
        if !send_request(&mut ws, link.requests()) {
            return closed("a request could not be sent");
        }
        let mut heard = false;
        match ws.read() {
            Ok(Message::Close(_)) => return closed("the add-on closed it"),
            Ok(message) => {
                let now = Instant::now();
                last_heard = now;
                pinged = None;
                if let Message::Binary(frame) = message {
                    heard = true;
                    for change in link.heard(&frame, now) {
                        sink(change, link);
                    }
                    sink(Change::Heard, link);
                }
            }
            Err(e) if timed_out(&e) => {}
            Err(_) => return closed("a read failed"),
        }
        // On every pass: the read queued a pong for any ping, and a write that would block
        // earlier, a log batch among them, is still queued.
        if ws.flush().is_err_and(|e| !timed_out(&e)) {
            return closed("a write failed");
        }
        if let Some(held) = link.take_conflict()
            && !send_outcome(&mut ws, &held, Verdict::Failed(Reason::Protocol))
        {
            return closed("an outcome could not be sent");
        }
        match offers(
            &mut Socket {
                ws: &mut ws,
                heard: Bytes::new(),
                requests: link.requests(),
            },
            updates,
            link,
            sink,
        ) {
            Ok(true) => {
                last_heard = Instant::now();
                pinged = None;
            }
            Ok(false) => {}
            Err(Lost) => return closed("the link went during a pull"),
        }
        if let Some(now) = changed()
            && sent != Some(now)
        {
            if !send_report(&mut ws, now) {
                return closed("the report could not be sent");
            }
            sent = Some(now);
        }
        if link.take_refresh() && !send_refresh(&mut ws) {
            return closed("a refresh request could not be sent");
        }
        // A frame heard this pass has already reached `sink`. Its acknowledgement, if it is
        // one, is taken here, and the next batch is built after it.
        if let Some(logged) = link.take_logged() {
            logs.logged(logged);
        }
        if let Some(frame) = logs.next(heard, Instant::now())
            && !send_frame(&mut ws, frame)
        {
            return closed("a log batch could not be sent");
        }
        let now = Instant::now();
        for change in link.tick(now) {
            sink(change, link);
        }
        match pinged {
            Some(at) if now.duration_since(at) >= timing.pong_within => {
                return closed("no answer to the ping");
            }
            Some(_) => {}
            None if now.duration_since(last_heard) >= timing.ping_every => {
                // A ping that would block stays queued, as any other send does.
                if ws
                    .send(Message::Ping(Vec::new().into()))
                    .is_err_and(|e| !timed_out(&e))
                {
                    return closed("a write failed");
                }
                pinged = Some(now);
            }
            None => {}
        }
    }
}

/// One look at the offer the add-on holds: if the device may start, pull it. Whether a pull ran
/// (it ended, or was dropped for a newer protocol); `Lost` if the link went during one. Frames
/// that are not chunks are the dashboard's: they go to `link` and `sink` as in the main loop.
pub fn offers(
    peer: &mut impl Peer,
    updates: &mut impl Updates,
    link: &mut Link,
    sink: &mut impl FnMut(Change, &Link),
) -> Result<bool, Lost> {
    let Some(offer) = link.held() else {
        return Ok(false);
    };
    let facts = updates.facts();
    if !may_start(facts) {
        return Ok(false);
    }
    let started = Instant::now();
    let Parts { target, mut tray } = updates.parts();
    let mut shown = false;
    let pulled = pull(
        peer,
        &mut Announce {
            inner: target,
            begun: || {
                shown = true;
                if let Some(tray) = &mut tray {
                    tray.updating(true);
                }
            },
        },
        &offer,
        facts,
        &Pace::default(),
        &mut |frame| {
            for change in link.heard(frame, Instant::now()) {
                sink(change, link);
            }
            sink(Change::Heard, link);
        },
    );
    let written = matches!(pulled, Pulled::Ended(Verdict::Written));
    // After a write the icon stays until the restart.
    if shown
        && !written
        && let Some(tray) = &mut tray
    {
        tray.updating(false);
    }
    updates.ended(&pulled);
    match pulled {
        Pulled::NotYet => Ok(false),
        Pulled::Restart => {
            log::info!("restarting to take the offer of {} bytes", offer.size);
            updates.restart();
            link.release();
            Ok(true)
        }
        Pulled::Ended(verdict) => {
            log_verdict(&offer, verdict, started.elapsed());
            link.release();
            if written {
                // `Socket::send` leaves a write that timed out queued: the restart waits for
                // the `Outcome` to leave. A lost one is the add-on's to cope with.
                if peer.flush(FLUSH_WITHIN).is_err() {
                    log::warn!("the outcome of the written image could not be flushed");
                }
                updates.written();
            }
            Ok(true)
        }
        // As outside a pull: the status is set and the session carries on. The target is
        // aborted and no outcome goes out, so the offer is dropped.
        Pulled::UpdateNeeded(_) => {
            log::info!("the add-on speaks a newer protocol; dropping its offer");
            for change in link.update_needed() {
                sink(change, link);
            }
            sink(Change::Heard, link);
            link.release();
            Ok(true)
        }
        Pulled::Lost => Err(Lost),
    }
}

/// Calls `begun` once the inner target has taken the offer, so a refused offer shows nothing.
struct Announce<'a, T, F> {
    inner: &'a mut T,
    begun: F,
}

impl<T: Target, F: FnMut()> Target for Announce<'_, T, F> {
    fn begin(&mut self, offer: &Offer) -> Result<(), crate::Begin> {
        self.inner.begin(offer)?;
        (self.begun)();
        Ok(())
    }

    fn write(&mut self, offset: u32, data: &[u8]) -> Result<(), crate::Fault> {
        self.inner.write(offset, data)
    }

    fn finish(&mut self) -> Result<(), crate::Fault> {
        self.inner.finish()
    }

    fn abort(&mut self) {
        self.inner.abort();
    }
}

/// How long the `Outcome` of a written image has to leave before the restart.
const FLUSH_WITHIN: Duration = Duration::from_millis(500);

fn log_verdict(offer: &Offer, verdict: Verdict, took: Duration) {
    match verdict {
        Verdict::Written => log::info!(
            "offer of {} bytes written in {} ms",
            offer.size,
            took.as_millis()
        ),
        Verdict::Refused(reason) => {
            log::info!("offer of {} bytes refused: {reason:?}", offer.size);
        }
        Verdict::Failed(reason) => {
            log::warn!("offer of {} bytes failed: {reason:?}", offer.size);
        }
    }
}

/// The socket as `pull` reads it. Reads time out as the session's do.
struct Socket<'a, S> {
    ws: &'a mut WebSocket<S>,
    heard: Bytes,
    requests: Option<&'static Requests>,
}

impl<S: Read + Write> Peer for Socket<'_, S> {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn send(&mut self, frame: &[u8]) -> Result<(), Lost> {
        match self.ws.send(Message::Binary(Bytes::copy_from_slice(frame))) {
            Ok(()) => Ok(()),
            Err(e) if timed_out(&e) => Ok(()),
            Err(_) => Err(Lost),
        }
    }

    /// Writes what `send` left queued, trying again for up to `within`.
    fn flush(&mut self, within: Duration) -> Result<(), Lost> {
        let deadline = Instant::now() + within;
        loop {
            match self.ws.flush() {
                Ok(()) => return Ok(()),
                Err(e) if timed_out(&e) && Instant::now() < deadline => {}
                Err(_) => return Err(Lost),
            }
        }
    }

    /// One read, whatever `wait` says: the stream's own timeout bounds it.
    fn recv(&mut self, _wait: Duration) -> Result<Heard<'_>, Lost> {
        loop {
            // A pull holds the session's loop, so a request leaves between its chunks here.
            if !send_request(self.ws, self.requests) {
                return Err(Lost);
            }
            let read = self.ws.read();
            // The read queued a pong for any ping.
            if self.ws.flush().is_err_and(|e| !timed_out(&e)) {
                return Err(Lost);
            }
            match read {
                Ok(Message::Binary(bytes)) => {
                    self.heard = bytes;
                    return Ok(Heard::Frame(&self.heard));
                }
                Ok(Message::Close(_)) => return Err(Lost),
                Ok(_) => {}
                Err(e) if timed_out(&e) => return Ok(Heard::Silence),
                Err(_) => return Err(Lost),
            }
        }
    }
}

/// An `Outcome` for an offer, sent from the stack.
fn send_outcome<S: Read + Write>(ws: &mut WebSocket<S>, offer: &Offer, verdict: Verdict) -> bool {
    let mut buf = [0; 64];
    let outcome = Outcome {
        kind: offer.kind,
        id: offer.id,
        verdict,
    };
    let Ok(len) = encode_into(&FromDevice::Outcome(outcome), &mut buf) else {
        unreachable!("an outcome fits {} bytes", buf.len());
    };
    match ws.send(Message::Binary(Bytes::copy_from_slice(&buf[..len]))) {
        Ok(()) => true,
        Err(e) => timed_out(&e),
    }
}

/// Sends one encoded frame. A write that would block stays queued and goes out with the next
/// flush.
fn send_frame<S: Read + Write>(ws: &mut WebSocket<S>, frame: &[u8]) -> bool {
    match ws.send(Message::Binary(Bytes::copy_from_slice(frame))) {
        Ok(()) => true,
        Err(e) => timed_out(&e),
    }
}

/// Encodes into a buffer on the stack. Only the socket's copy of the message is made, once
/// per connection. A write that would block stays queued and goes out with the next flush.
fn send_report<S: Read + Write>(ws: &mut WebSocket<S>, report: Report) -> bool {
    let mut buf = [0; REPORT_BYTES];
    let Ok(len) = encode_into(&FromDevice::Report(report), &mut buf) else {
        log::error!("link: the report does not fit its buffer");
        return true;
    };
    match ws.send(Message::Binary(Bytes::copy_from_slice(&buf[..len]))) {
        Ok(()) => true,
        Err(e) => timed_out(&e),
    }
}

/// A `Refresh`, encoded on the stack.
fn send_refresh<S: Read + Write>(ws: &mut WebSocket<S>) -> bool {
    let mut buf = [0; 8];
    let Ok(len) = encode_into(&FromDevice::Refresh, &mut buf) else {
        unreachable!("a refresh fits {} bytes", buf.len());
    };
    send_frame(ws, &buf[..len])
}

/// Writes the next `Request`, if one may go now, encoded on the stack.
fn send_request<S: Read + Write>(ws: &mut WebSocket<S>, requests: Option<&Requests>) -> bool {
    let Some(request) = requests.and_then(|r| r.take(Instant::now())) else {
        return true;
    };
    let mut buf = [0; protocol::FRAME_TARGET];
    let Ok(len) = encode_into(&FromDevice::Request(request), &mut buf) else {
        unreachable!("a request fits {} bytes", buf.len());
    };
    send_frame(ws, &buf[..len])
}

/// What `step` needs of the world, so tests need not wait.
struct World<N, Z> {
    now: N,
    sleep: Z,
}

/// Sleeps until `until`, calling `tick` when the rules ask.
fn wait<N: FnMut() -> Instant, Z: FnMut(Duration)>(
    world: &mut World<N, Z>,
    until: Instant,
    link: &mut Link,
    sink: &mut impl FnMut(Change, &Link),
) {
    loop {
        let now = (world.now)();
        for change in link.tick(now) {
            sink(change, link);
        }
        let next = link.next_tick().map_or(until, |t| t.min(until));
        if now >= until {
            return;
        }
        (world.sleep)(
            next.saturating_duration_since(now)
                .max(Duration::from_millis(1)),
        );
    }
}

/// One attempt and the wait after it. `parked` is set once the settings can never connect.
#[allow(
    clippy::too_many_arguments,
    reason = "each one is a different thing the attempt needs"
)]
fn step<S: Read + Write, N: FnMut() -> Instant, Z: FnMut(Duration)>(
    settings: &Settings,
    timing: &Timing,
    connect: &mut impl FnMut(&Settings) -> io::Result<S>,
    report: &mut impl FnMut() -> Option<Report>,
    changed: &mut impl FnMut() -> Option<Report>,
    updates: &mut impl Updates,
    logs: &mut Feed<impl Logs>,
    link: &mut Link,
    sink: &mut impl FnMut(Change, &Link),
    world: &mut World<N, Z>,
    parked: &mut bool,
) {
    match connect(settings) {
        Ok(stream) => {
            // Asked once the connection is open, so it says what is known now.
            let report = report();
            session(
                stream, settings, timing, report, changed, updates, logs, link, sink,
            );
        }
        Err(e) if e.kind() == io::ErrorKind::Unsupported => {
            if !*parked {
                *parked = true;
                log::error!("these settings cannot connect on this build; waiting");
            }
            // Only the rules' grace runs.
            link.closed((world.now)());
            let until = (world.now)() + Duration::from_secs(60);
            wait(world, until, link, sink);
            return;
        }
        Err(_) => link.closed((world.now)()),
    }
    let until = (world.now)() + link.retry_in();
    wait(world, until, link, sink);
}

/// Never returns. `connect` opens a stream; `report` says what the device runs, asked after
/// each connection opens (never for one that fails) and sent on it, and it must not block;
/// `changed` says what it runs now, `Some` only when a fact may have changed, and a connection
/// sends it again if it differs from what it sent; `updates` takes offered images (see `session`);
/// `logs` sends the device's log lines (see `session`); `sink` gets each change and must not block.
#[allow(
    clippy::too_many_arguments,
    reason = "each one is a different thing the link needs"
)]
pub fn run<S: Read + Write>(
    settings: &Settings,
    timing: &Timing,
    mut connect: impl FnMut(&Settings) -> io::Result<S>,
    mut report: impl FnMut() -> Option<Report>,
    mut changed: impl FnMut() -> Option<Report>,
    mut updates: impl Updates,
    mut logs: Feed<impl Logs>,
    mut sink: impl FnMut(Change, &Link),
    mut link: Link,
) -> ! {
    let mut world = World {
        now: Instant::now,
        sleep: std::thread::sleep,
    };
    let mut parked = false;
    loop {
        step(
            settings,
            timing,
            &mut connect,
            &mut report,
            &mut changed,
            &mut updates,
            &mut logs,
            &mut link,
            &mut sink,
            &mut world,
            &mut parked,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::{GRACE, Status};

    fn settings() -> Settings {
        Settings {
            host: "localhost".into(),
            port: 1,
            token: Secret::new("invented-token"),
            pin: None,
            device: "a1b2c3".into(),
            firmware: "0.0.0".into(),
        }
    }

    #[test]
    fn lost_is_reported_while_the_server_is_down() {
        let start = Instant::now();
        let elapsed = Cell::new(Duration::ZERO);
        let mut world = World {
            now: || start + elapsed.get(),
            sleep: |d| elapsed.set(elapsed.get() + d),
        };
        let mut link = Link::new(64);
        let mut seen = Vec::new();
        let mut connect = |_: &Settings| -> io::Result<TcpStream> {
            Err(io::ErrorKind::ConnectionRefused.into())
        };
        let mut parked = false;
        while link.status() != Status::Lost {
            assert!(elapsed.get() < GRACE * 2, "never lost");
            step(
                &settings(),
                &Timing::default(),
                &mut connect,
                &mut || None,
                &mut || None,
                &mut Idle,
                &mut Feed::off(),
                &mut link,
                &mut |c, _| seen.push(c),
                &mut world,
                &mut parked,
            );
        }
        assert_eq!(seen, [Change::Status(Status::Lost)]);
        assert!(elapsed.get() >= GRACE && elapsed.get() < GRACE + Duration::from_secs(120));
    }

    #[test]
    fn a_connection_that_fails_never_asks_for_the_report() {
        let start = Instant::now();
        let elapsed = Cell::new(Duration::ZERO);
        let mut world = World {
            now: || start + elapsed.get(),
            sleep: |d| elapsed.set(elapsed.get() + d),
        };
        let (mut link, mut parked, mut asked) = (Link::new(64), false, 0);
        let mut connect = |_: &Settings| -> io::Result<TcpStream> {
            Err(io::ErrorKind::ConnectionRefused.into())
        };
        for _ in 0..3 {
            step(
                &settings(),
                &Timing::default(),
                &mut connect,
                &mut || {
                    asked += 1;
                    None
                },
                &mut || None,
                &mut Idle,
                &mut Feed::off(),
                &mut link,
                &mut |_, _| {},
                &mut world,
                &mut parked,
            );
        }
        assert_eq!(asked, 0);
    }

    #[test]
    fn a_pinned_device_opens_nothing_and_waits() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut pinned = settings();
        pinned.port = listener.local_addr().unwrap().port();
        pinned.host = "127.0.0.1".into();
        pinned.pin = Some(vec![1, 2, 3]);

        let start = Instant::now();
        let elapsed = Cell::new(Duration::ZERO);
        let mut world = World {
            now: || start + elapsed.get(),
            sleep: |d| elapsed.set(elapsed.get() + d),
        };
        let mut link = Link::new(64);
        let (mut tries, mut parked) = (0, false);
        let mut connect = |s: &Settings| {
            tries += 1;
            plain(s, &Timing::default())
        };
        let mut seen = Vec::new();
        for _ in 0..2 {
            step(
                &pinned,
                &Timing::default(),
                &mut connect,
                &mut || None,
                &mut || None,
                &mut Idle,
                &mut Feed::off(),
                &mut link,
                &mut |c, _| seen.push(c),
                &mut world,
                &mut parked,
            );
        }
        // It waits a minute each time; the log line is guarded by `parked`.
        assert_eq!(elapsed.get(), Duration::from_secs(120));
        assert!(parked);
        assert_eq!(tries, 2);
        assert!(listener.accept().is_err(), "a socket was opened");
        assert!(seen.is_empty());
    }

    #[test]
    fn the_connected_line_names_the_addon() {
        let (build, _) = Build::new("0.1.0+abc1234");
        let took = Duration::from_millis(212);
        assert_eq!(
            connected_line(true, took, build),
            "connected in 212 ms, add-on 0.1.0+abc1234"
        );
        assert_eq!(
            connected_line(false, took, build),
            "connected again in 212 ms, add-on 0.1.0+abc1234"
        );
        assert_eq!(
            connected_line(true, took, Build::new("").0),
            "connected in 212 ms, add-on unknown"
        );
    }

    #[test]
    fn a_response_names_its_build_or_none() {
        let mut headers = http::HeaderMap::new();
        assert!(addon_build(&headers).is_empty());
        headers.insert(ADDON_HEADER, "0.1.0+abc1234".parse().unwrap());
        assert_eq!(addon_build(&headers).as_str(), "0.1.0+abc1234");
        let long = "1".repeat(protocol::BUILD_MAX + 5);
        headers.insert(ADDON_HEADER, long.parse().unwrap());
        assert_eq!(addon_build(&headers).as_str().len(), protocol::BUILD_MAX);
    }
}

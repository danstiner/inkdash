use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use protocol::{ADDON_HEADER, Build, CURRENT, FromDevice, Hello, Report, Secret, encode_into};
use tungstenite::handshake::client::{ClientHandshake, generate_key};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Bytes, Error, HandshakeError, Message, WebSocket, http};

use crate::report::REPORT_BYTES;
use crate::session::{Dead, Event, Says, Session, Updates};
use crate::{Change, Link};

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

/// One connection: the upgrade, then a [`Session`] fed from the socket until it ends.
///
/// The stream's reads must time out after `timing.read`, as `plain`'s do: each read, a frame or
/// a silence, is one step of the session, so that is how often `changed` and `updates` are
/// asked and the rules' `tick` runs. `report` is sent right after the upgrade.
///
/// An `Offer` stands until its `Outcome` or the close, and is pulled into `updates.target()`
/// once `may_start` allows. A pull does not hold the loop: each chunk is one step like any other
/// frame, so states still reach `link` and `sink`, a changed report still goes out and a quiet
/// add-on is still pinged while an image comes in. A second `Offer` while one stands, waiting or
/// mid-pull, fails the first with `Protocol` and drops both.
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
    link: &mut Link,
    sink: &mut impl FnMut(Change, &Link),
) -> End {
    let end = run_session(
        stream, settings, timing, report, changed, updates, link, sink,
    );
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
    let (mut session, first) = Session::open(report, timing, opened);
    let why = converse(&mut ws, &mut session, first, changed, updates, link, sink);
    session.close(updates);
    log::info!("closed after {} ms: {why}", opened.elapsed().as_millis());
    End::Closed
}

/// Feeds `session` from the socket and sends what it says, until the connection ends. Returns
/// why it ended.
fn converse<S: Read + Write>(
    ws: &mut WebSocket<S>,
    session: &mut Session,
    first: Says,
    changed: &mut impl FnMut() -> Option<Report>,
    updates: &mut impl Updates,
    link: &mut Link,
    sink: &mut impl FnMut(Change, &Link),
) -> &'static str {
    let mut says = first;
    loop {
        if let Err(why) = say(ws, &says) {
            return why;
        }
        let read = match ws.read() {
            Ok(Message::Close(_)) => return "the add-on closed it",
            Ok(message) => Some(message),
            Err(e) if timed_out(&e) => None,
            Err(_) => return "a read failed",
        };
        // The read queued a pong for any ping.
        if read.is_some() && ws.flush().is_err_and(|e| !timed_out(&e)) {
            return "a write failed";
        }
        let event = match &read {
            Some(Message::Binary(frame)) => Event::Frame(frame),
            Some(_) => Event::Alive,
            None => Event::Silence,
        };
        says = match session.step(event, &mut Instant::now, changed, updates, link, sink) {
            Ok(says) => says,
            Err(Dead) => return "no answer to the ping",
        };
    }
}

/// Sends what a step said. `Err` is why the connection is over.
fn say<S: Read + Write>(ws: &mut WebSocket<S>, says: &Says) -> Result<(), &'static str> {
    for message in says.messages() {
        if !send(ws, &message) {
            return Err(match message {
                FromDevice::Report(_) => "the report could not be sent",
                FromDevice::Want(_) => "the link went during a pull",
                FromDevice::Outcome(_) => "an outcome could not be sent",
            });
        }
    }
    if says.ping && ws.send(Message::Ping(Vec::new().into())).is_err() {
        return Err("a write failed");
    }
    Ok(())
}

/// Encodes into a buffer on the stack, so only the socket's copy of the message is made. A
/// write that would block stays queued and goes out with the next flush. `false` when the
/// connection is gone.
fn send<S: Read + Write>(ws: &mut WebSocket<S>, message: &FromDevice) -> bool {
    let mut buf = [0; REPORT_BYTES];
    let Ok(len) = encode_into(message, &mut buf) else {
        match message {
            FromDevice::Report(_) => log::error!("link: the report does not fit its buffer"),
            FromDevice::Want(_) | FromDevice::Outcome(_) => {
                unreachable!("a want or outcome fits {} bytes", buf.len())
            }
        }
        return true;
    };
    match ws.send(Message::Binary(Bytes::copy_from_slice(&buf[..len]))) {
        Ok(()) => true,
        Err(e) => timed_out(&e),
    }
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
                stream, settings, timing, report, changed, updates, link, sink,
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
/// `sink` gets each change and must not block.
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
    use crate::{GRACE, Idle, Status};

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

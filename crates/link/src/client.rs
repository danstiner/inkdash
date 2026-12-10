use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use protocol::{CURRENT, Hello, Secret};
use tungstenite::handshake::client::{ClientHandshake, generate_key};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Error, HandshakeError, Message, http};

use crate::{Change, Link};

/// Where the add-on is and how the device introduces itself. `Debug` shows neither the
/// host nor the token.
pub struct Settings {
    pub host: String,
    pub port: u16,
    pub token: Secret,
    /// A pinned certificate: this build has no TLS, so it cannot connect when one is set.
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

/// How long the link waits for each thing.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// Connecting to each address gives up after this, and so does the upgrade, give or take
    /// one read.
    pub connect: Duration,
    /// A read gives up after this, so the rules' `tick` runs.
    pub read: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            connect: Duration::from_secs(10),
            read: Duration::from_secs(5),
        }
    }
}

/// How a session ended. Either way the rules have been told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Closed,
    /// The add-on answered 401.
    Refused,
}

const BUFFER: usize = 4 * 1024;
const MAX_MESSAGE: usize = 256 * 1024;

/// Connects a `TcpStream` with `timing`'s timeouts. `Unsupported` when the settings hold a
/// pin: a pinned device does not speak plain.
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

fn timed_out(e: &Error) -> bool {
    matches!(e, Error::Io(io) if matches!(io.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut))
}

/// One connection over any stream, until it ends. The stream's reads must time out after
/// `timing.read`, as `plain`'s do. Binary frames go to the rules; the add-on's pings are
/// answered.
pub fn session<S: Read + Write>(
    stream: S,
    settings: &Settings,
    timing: &Timing,
    link: &mut Link,
    sink: &mut impl FnMut(Change, &Link),
) -> End {
    let end = run_session(stream, settings, timing, link, sink);
    match end {
        End::Closed => link.closed(Instant::now()),
        End::Refused => link.refused(Instant::now()),
    }
    end
}

fn run_session<S: Read + Write>(
    stream: S,
    settings: &Settings,
    timing: &Timing,
    link: &mut Link,
    sink: &mut impl FnMut(Change, &Link),
) -> End {
    let request = match request(settings) {
        Ok(request) => request,
        Err(e) => {
            // The error names the cause only, never the header value or the host.
            log::warn!("link: the upgrade request cannot be built: {e}");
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
        return End::Closed;
    };
    // A read timeout in the handshake is retried until the deadline when the stream reports
    // `WouldBlock`, as unix sockets do. A stream that reports `TimedOut` fails the handshake.
    let mut attempt = mid.handshake();
    let mut ws = loop {
        match attempt {
            Ok((ws, _)) => break ws,
            Err(HandshakeError::Interrupted(mid)) if Instant::now() < deadline => {
                attempt = mid.handshake();
            }
            Err(HandshakeError::Failure(Error::Http(response)))
                if response.status() == http::StatusCode::UNAUTHORIZED =>
            {
                return End::Refused;
            }
            Err(_) => return End::Closed,
        }
    };
    log::debug!("link: connected");
    loop {
        match ws.read() {
            Ok(Message::Close(_)) => return End::Closed,
            Ok(message) => {
                let now = Instant::now();
                if let Message::Binary(frame) = message {
                    for change in link.heard(&frame, now) {
                        sink(change, link);
                    }
                }
                // Pongs for the add-on's pings are queued by the read.
                if ws.flush().is_err_and(|e| !timed_out(&e)) {
                    return End::Closed;
                }
            }
            Err(e) if timed_out(&e) => {}
            Err(_) => return End::Closed,
        }
        let now = Instant::now();
        for change in link.tick(now) {
            sink(change, link);
        }
    }
}

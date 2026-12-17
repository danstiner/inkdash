//! Screen captures on request, saved as PNG files.
//!
//! A file named `capture-request` in the captures directory asks every connected device for a
//! capture; each finished one is written to `captures/<device>-<UTC time>-<id>.png` below it.

use std::convert::Infallible;
use std::fs::{self, File};
use std::io::{BufWriter, ErrorKind};
use std::mem;
use std::path::{Path, PathBuf};
use std::time::Duration;

use capture::Decoder;
use jiff::Timestamp;
use protocol::{Capture, Captured, Part};
use tokio::sync::broadcast;
use tokio::time::{Instant, interval, sleep_until};

/// The name of the file whose appearance asks for a capture.
const REQUEST_FILE: &str = "capture-request";
/// How often the directory is checked for the request file.
const CHECK_EVERY: Duration = Duration::from_secs(2);
/// The most bytes of frame a capture may announce, so a device cannot make the add-on allocate
/// without limit.
const MAX_BYTES: u32 = 16 * 1024 * 1024;
/// How long a capture may go without an answer, from the request or from the last message.
const QUIET_LIMIT: Duration = Duration::from_secs(60);

/// The captures directory, and the requests made in it.
#[derive(Clone)]
pub struct Captures {
    dir: PathBuf,
    requests: broadcast::Sender<u32>,
}

impl Captures {
    pub fn new(dir: PathBuf) -> Self {
        Captures {
            dir,
            requests: broadcast::channel(4).0,
        }
    }

    /// Checks for the request file and, when it is there, removes it and asks every connected
    /// device for a capture with a fresh id. Never returns.
    pub async fn watch(self) -> Infallible {
        let file = self.dir.join(REQUEST_FILE);
        let mut id = 0u32;
        let mut tick = interval(CHECK_EVERY);
        let mut warned = false;
        loop {
            tick.tick().await;
            // Only a plain file is a request.
            if !file.is_file() {
                warned = false;
                continue;
            }
            if let Err(e) = fs::remove_file(&file) {
                if !mem::replace(&mut warned, true) {
                    log::warn!("capture: cannot remove {}: {e}", file.display());
                }
                continue;
            }
            warned = false;
            id = id.wrapping_add(1);
            let devices = self.requests.send(id).unwrap_or(0);
            log::info!("capture: requested {id} of {devices} device(s)");
        }
    }

    /// One device's side of the captures, for a connection that has just opened.
    pub fn session(&self) -> Capturing {
        Capturing {
            requests: Some(self.requests.subscribe()),
            dir: self.dir.clone(),
            state: State::Idle,
            deadline: None,
        }
    }
}

/// One connection's capture: asked for, receiving, or neither.
pub struct Capturing {
    requests: Option<broadcast::Receiver<u32>>,
    dir: PathBuf,
    state: State,
    /// When the capture in flight is given up on.
    deadline: Option<Instant>,
}

enum State {
    Idle,
    /// A request is sent, and nothing has come back.
    Asked(u32),
    Receiving(Receiving),
}

/// A capture's frame as far as it has arrived.
struct Receiving {
    id: u32,
    width: u16,
    height: u16,
    decoder: Decoder,
    frame: Vec<u8>,
    pieces: u32,
}

impl State {
    fn id(&self) -> Option<u32> {
        match self {
            State::Idle => None,
            State::Asked(id) => Some(*id),
            State::Receiving(r) => Some(r.id),
        }
    }
}

impl Capturing {
    /// A session with no requests: nothing is ever asked.
    pub fn none() -> Self {
        Capturing {
            requests: None,
            dir: PathBuf::new(),
            state: State::Idle,
            deadline: None,
        }
    }

    /// The id of the next request, or `None` once a capture in flight has gone `QUIET_LIMIT`
    /// without a message and been given up on. Never when there is nothing to wait for.
    pub async fn next(&mut self, device: &str) -> Option<u32> {
        let deadline = self.deadline;
        let expired = async {
            match deadline {
                Some(deadline) => sleep_until(deadline).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            id = self.requested() => Some(id),
            () = expired => {
                self.give_up(device);
                None
            }
        }
    }

    /// The id of the next request, or never when there is no captures directory.
    async fn requested(&mut self) -> u32 {
        loop {
            match self.requests.as_mut() {
                Some(requests) => match requests.recv().await {
                    Ok(id) => return id,
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => self.requests = None,
                },
                None => std::future::pending().await,
            }
        }
    }

    /// The message that asks the device for capture `id`, unless one is already in flight.
    pub fn ask(&mut self, id: u32, device: &str) -> Option<Capture> {
        if !matches!(self.state, State::Idle) {
            log::info!("capture: {device} is busy, request {id} ignored");
            return None;
        }
        self.state = State::Asked(id);
        self.deadline = Some(Instant::now() + QUIET_LIMIT);
        Some(Capture { id })
    }

    /// Gives up on the capture in flight, and logs why.
    fn give_up(&mut self, device: &str) {
        let reason = match self.state {
            State::Idle => return,
            State::Asked(_) => "no answer",
            State::Receiving(_) => "stopped answering",
        };
        log::warn!("capture: {device} failed: {reason}");
        self.state = State::Idle;
        self.deadline = None;
    }

    /// Takes one message of the answer: starts saving the PNG at the end, or logs why there is
    /// none.
    pub fn heard(&mut self, captured: Captured, device: &str) {
        let state = mem::replace(&mut self.state, State::Idle);
        if state.id() != Some(captured.id) {
            log::debug!("capture: {device} sent a capture message nobody asked for");
            self.state = state;
            return;
        }
        let result = match (state, captured.part) {
            (_, Part::Failed(reason)) => Err(reason.escape_debug().to_string()),
            (
                State::Asked(id),
                Part::Begin {
                    width,
                    height,
                    bytes,
                },
            ) => begin(id, width, height, bytes).map(State::Receiving),
            (State::Receiving(mut r), Part::Piece(piece)) => {
                match r.decoder.feed(piece, &mut r.frame) {
                    Ok(()) => {
                        r.pieces += 1;
                        Ok(State::Receiving(r))
                    }
                    Err(e) => Err(format!("a piece did not decode ({e:?})")),
                }
            }
            (
                State::Receiving(r),
                Part::End {
                    pieces,
                    bytes,
                    hash,
                },
            ) => end(&self.dir, device, r, pieces, bytes, hash).map(|()| State::Idle),
            _ => Err("messages out of order".into()),
        };
        match result {
            Ok(State::Idle) => self.deadline = None,
            Ok(state) => {
                self.state = state;
                self.deadline = Some(Instant::now() + QUIET_LIMIT);
            }
            Err(reason) => {
                self.deadline = None;
                log::warn!("capture: {device} failed: {reason}");
            }
        }
    }

    /// Logs a capture that the connection's end cut short.
    pub fn dropped(&self, device: &str) {
        if !matches!(self.state, State::Idle) {
            log::warn!("capture: {device} failed: the connection ended");
        }
    }
}

/// The state for a frame of `width` by `height` pixels, 4 bits each, in `bytes` bytes.
fn begin(id: u32, width: u16, height: u16, bytes: u32) -> Result<Receiving, String> {
    let row = usize::from(width).div_ceil(2);
    if bytes > MAX_BYTES || usize::from(height) * row != bytes as usize {
        return Err(format!("{bytes} bytes do not fit {width} x {height}"));
    }
    Ok(Receiving {
        id,
        width,
        height,
        decoder: Decoder::new(bytes as usize),
        frame: vec![0; bytes as usize],
        pieces: 0,
    })
}

/// Checks the totals of a finished capture against what arrived, and starts saving the PNG on
/// a blocking thread, which logs the outcome.
fn end(
    dir: &Path,
    device: &str,
    r: Receiving,
    pieces: u32,
    bytes: u32,
    hash: u32,
) -> Result<(), String> {
    let Receiving {
        id,
        width,
        height,
        decoder,
        frame,
        pieces: received,
        ..
    } = r;
    let decoded = decoder.decoded();
    let ours = decoder
        .finish()
        .map_err(|_| format!("only {decoded} of {} bytes arrived", frame.len()))?;
    if pieces != received || bytes as usize != frame.len() || hash != ours {
        return Err("the totals do not match what arrived".into());
    }
    let (dir, device) = (dir.to_path_buf(), device.to_string());
    tokio::task::spawn_blocking(
        move || match save(&dir, &device, id, width, height, &frame) {
            Ok(path) => log::info!("capture: {device} saved {}", path.display()),
            Err(e) => log::warn!("capture: {device} failed: {e}"),
        },
    );
    Ok(())
}

/// Writes `frame` as a 4-bit greyscale PNG in `dir/captures`, and returns its path. A file
/// that did not finish is removed.
fn save(
    dir: &Path,
    device: &str,
    id: u32,
    width: u16,
    height: u16,
    frame: &[u8],
) -> Result<PathBuf, String> {
    let dir = dir.join("captures");
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    // The name comes from a request header: keep it to characters safe in a file name.
    let device: String = device
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let time = Timestamp::now().strftime("%Y%m%dT%H%M%SZ");
    let (path, file) = create(&dir, &format!("{device}-{time}-{id}"))?;
    let written = (|| {
        let mut png = png::Encoder::new(BufWriter::new(file), width.into(), height.into());
        png.set_color(png::ColorType::Grayscale);
        png.set_depth(png::BitDepth::Four);
        let mut writer = png.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(frame).map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())
    })();
    match written {
        Ok(()) => Ok(path),
        Err(e) => {
            let _ = fs::remove_file(&path);
            Err(format!("cannot write {}: {e}", path.display()))
        }
    }
}

/// Creates `dir/<stem>.png`, or with `-1`, `-2`, ... after the stem when that exists, and never
/// replaces a file.
pub fn create(dir: &Path, stem: &str) -> Result<(PathBuf, File), String> {
    for n in 0.. {
        let name = if n == 0 {
            format!("{stem}.png")
        } else {
            format!("{stem}-{n}.png")
        };
        let path = dir.join(name);
        match File::options().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("cannot create {}: {e}", path.display())),
        }
    }
    unreachable!()
}

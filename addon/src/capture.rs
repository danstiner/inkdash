//! Screen captures on request, saved as PNG files.
//!
//! A file named `capture-request` in the captures directory asks every connected device for a
//! capture; each finished one is written to `captures/<device>-<UTC time>.png` below it.

use std::convert::Infallible;
use std::fs::{self, File};
use std::io::BufWriter;
use std::mem;
use std::path::{Path, PathBuf};
use std::time::Duration;

use capture::Decoder;
use jiff::Timestamp;
use protocol::{Capture, Captured, Part};
use tokio::sync::broadcast;
use tokio::time::interval;

/// The name of the file whose appearance asks for a capture.
const REQUEST_FILE: &str = "capture-request";
/// How often the directory is checked for the request file.
const CHECK_EVERY: Duration = Duration::from_secs(2);
/// The most bytes of frame a capture may announce, so a device cannot make the add-on allocate
/// without limit.
const MAX_BYTES: u32 = 16 * 1024 * 1024;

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
        loop {
            tick.tick().await;
            if !file.exists() {
                continue;
            }
            if let Err(e) = fs::remove_file(&file) {
                log::warn!("capture: cannot remove {}: {e}", file.display());
                continue;
            }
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
        }
    }
}

/// One connection's capture: asked for, receiving, or neither.
pub struct Capturing {
    requests: Option<broadcast::Receiver<u32>>,
    dir: PathBuf,
    state: State,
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
        }
    }

    /// The id of the next request, or never when there is no captures directory.
    pub async fn requested(&mut self) -> u32 {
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
            log::debug!("capture: {device} is busy, request {id} ignored");
            return None;
        }
        self.state = State::Asked(id);
        Some(Capture { id })
    }

    /// Takes one message of the answer: saves the PNG at the end, or logs why there is none.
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
            Ok(state) => self.state = state,
            Err(reason) => log::warn!("capture: {device} failed: {reason}"),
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

/// Checks the totals of a finished capture against what arrived, and saves the PNG.
fn end(
    dir: &Path,
    device: &str,
    r: Receiving,
    pieces: u32,
    bytes: u32,
    hash: u32,
) -> Result<(), String> {
    let Receiving {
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
    let path = save(dir, device, width, height, &frame)?;
    log::info!("capture: {device} saved {}", path.display());
    Ok(())
}

/// Writes `frame` as a 4-bit greyscale PNG in `dir/captures`, and returns its path. A file
/// that did not finish is removed.
fn save(
    dir: &Path,
    device: &str,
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
    let path = dir.join(format!("{device}-{time}.png"));
    let written = (|| {
        let file = File::create(&path).map_err(|e| e.to_string())?;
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

//! The server's talk loop with a test device that answers capture requests: a request file
//! makes the add-on ask, and a finished capture becomes a PNG whose pixels are the device's.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use addon::capture::Captures;
use addon::server::{Encoded, Server, Timing, token_matches};
use capture::{Encoder, Fnv};
use futures_util::{SinkExt, StreamExt};
use protocol::{
    CURRENT, Context, FromDevice, Hello, Read, Secret, TimeZone, ToDevice, UtcMillis, decode,
    encode,
};
use tokio::io::{DuplexStream, duplex};
use tokio::sync::watch;
use tokio::time::sleep;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::http::Request;
use tokio_tungstenite::{WebSocketStream, client_async};

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
const TIMING: Timing = Timing {
    heartbeat_every: Duration::from_secs(3600),
    quiet_limit: Duration::from_secs(3600),
    upgrade_within: Duration::from_secs(10),
};
const WIDTH: u16 = 4;
const HEIGHT: u16 = 6;

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Lines;

impl log::Log for Lines {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        LINES
            .lock()
            .unwrap()
            .push(format!("{} {}", record.level(), record.args()));
    }

    fn flush(&self) {}
}

/// The lines logged about `device`'s captures so far.
fn lines(device: &str) -> Vec<String> {
    let marker = format!("capture: {device} ");
    let lines = LINES.lock().unwrap();
    lines
        .iter()
        .filter(|l| l.contains(&marker))
        .cloned()
        .collect()
}

/// Waits until a line about `device`'s captures contains `text`, and returns it.
async fn logged(device: &str, text: &str) -> String {
    // Saving runs on a blocking thread, which paused time does not wait for: wait in real time.
    for _ in 0..2000 {
        if let Some(line) = lines(device).into_iter().find(|l| l.contains(text)) {
            return line;
        }
        sleep(Duration::from_millis(100)).await;
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no line with {text:?}; have {:?}", lines(device));
}

/// A dedicated directory for one test.
fn dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("capture")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A device connected to a server that makes captures in `dir`, if given.
async fn connect(device: &str, dir: Option<&Path>) -> WebSocketStream<DuplexStream> {
    let _ = log::set_logger(&Lines);
    log::set_max_level(log::LevelFilter::Trace);
    let (_states, rx) = watch::channel::<Encoded>(None);
    let context = || Context {
        now: UtcMillis(0),
        tz: TimeZone {
            offset_s: 0,
            next: None,
        },
    };
    let allow = |_: &Hello, token: &Secret| token_matches(&Secret::new(TOKEN), token);
    let mut server = Server::new(allow, rx, context, TIMING);
    if let Some(dir) = dir {
        let captures = Captures::new(dir.to_path_buf());
        tokio::spawn(captures.clone().watch());
        server = server.captures(captures);
    }
    let server = Arc::new(server);
    let (near, far) = duplex(64 * 1024);
    tokio::spawn(async move { server.handle(far).await });
    let hello = Hello {
        protocol: CURRENT,
        device: device.into(),
        firmware: "0.0.0".into(),
    };
    let mut request = Request::builder()
        .uri("ws://house/live")
        .header("Host", "house")
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header(
            "Sec-WebSocket-Key",
            tokio_tungstenite::tungstenite::handshake::client::generate_key(),
        )
        .header("Authorization", format!("Bearer {TOKEN}"));
    for (name, value) in hello.headers() {
        request = request.header(name, value);
    }
    client_async(request.body(()).unwrap(), near)
        .await
        .unwrap()
        .0
}

/// Asks for a capture by creating the request file.
fn request(dir: &Path) {
    fs::write(dir.join("capture-request"), b"").unwrap();
}

/// Waits for the add-on's request for a capture, and returns its id.
async fn asked(ws: &mut WebSocketStream<DuplexStream>) -> u32 {
    loop {
        let Message::Binary(bytes) = ws.next().await.unwrap().unwrap() else {
            continue;
        };
        if let Ok(Read::Message(ToDevice::Capture(capture))) = decode::<ToDevice>(&bytes) {
            return capture.id;
        }
    }
}

async fn say(ws: &mut WebSocketStream<DuplexStream>, id: u32, part: protocol::Part<'_>) {
    let message = FromDevice::Captured(protocol::Captured { id, part });
    ws.send(Message::Binary(encode(&message).into()))
        .await
        .unwrap();
}

/// The frame, with runs and literals: two pixels a byte, rows of three bytes.
fn frame() -> Vec<u8> {
    vec![
        0xF0, 0xF0, 0xF0, 0xF0, 0x12, 0x34, 0x55, 0x55, 0x55, 0x0F, 0xFF, 0xF0,
    ]
}

/// How a test device answers.
#[derive(Clone, Copy, PartialEq)]
enum Answer {
    Good,
    BadHash,
    /// The last piece never comes, but the totals are of the whole frame.
    Short,
    Failed,
    /// The connection ends after the first piece.
    Dropped,
}

/// Answers capture `id` with `frame()` as `answer` says.
async fn answer(ws: &mut WebSocketStream<DuplexStream>, id: u32, answer: Answer) {
    if answer == Answer::Failed {
        say(ws, id, protocol::Part::Failed("no memory")).await;
        return;
    }
    let frame = frame();
    let begin = protocol::Part::Begin {
        width: WIDTH,
        height: HEIGHT,
        bytes: frame.len() as u32,
    };
    say(ws, id, begin).await;
    let mut pieces = Vec::new();
    let mut buffer = [0; 4];
    let mut encoder = Encoder::new(&mut buffer);
    let mut keep = |piece: &[u8]| -> Result<(), ()> {
        pieces.push(piece.to_vec());
        Ok(())
    };
    encoder.push(&frame, &mut keep).unwrap();
    let totals = encoder.finish(&mut keep).unwrap();
    assert!(pieces.len() > 2, "the frame comes in several pieces");
    assert_eq!(totals.hash, {
        let mut hash = Fnv::new();
        hash.update(&frame);
        hash.value()
    });
    let sent = if answer == Answer::Short {
        pieces.len() - 1
    } else {
        pieces.len()
    };
    for (n, piece) in pieces[..sent].iter().enumerate() {
        say(ws, id, protocol::Part::Piece(piece)).await;
        if answer == Answer::Dropped && n == 0 {
            ws.close(None).await.unwrap();
            return;
        }
    }
    let end = protocol::Part::End {
        pieces: totals.pieces as u32,
        bytes: totals.bytes as u32,
        hash: totals.hash ^ u32::from(answer == Answer::BadHash),
    };
    say(ws, id, end).await;
}

/// The PNG files saved in `dir`.
fn saved(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir.join("captures")) else {
        return Vec::new();
    };
    entries.map(|e| e.unwrap().path()).collect()
}

/// A PNG's size, bit depth, colour type and pixel bytes.
fn read_png(path: &Path) -> (u32, u32, png::BitDepth, png::ColorType, Vec<u8>) {
    let mut reader = png::Decoder::new(std::io::BufReader::new(fs::File::open(path).unwrap()))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    pixels.truncate(info.buffer_size());
    (
        info.width,
        info.height,
        info.bit_depth,
        info.color_type,
        pixels,
    )
}

#[tokio::test(start_paused = true)]
async fn a_request_file_makes_a_capture_that_is_saved_as_a_png() {
    let dir = dir("good");
    let mut ws = connect("dev-good", Some(&dir)).await;
    request(&dir);
    let id = asked(&mut ws).await;
    assert!(
        !dir.join("capture-request").exists(),
        "the request is taken"
    );
    answer(&mut ws, id, Answer::Good).await;

    let line = logged("dev-good", "saved").await;
    let files = saved(&dir);
    assert_eq!(files.len(), 1);
    let name = files[0].file_name().unwrap().to_str().unwrap();
    assert!(
        name.starts_with("dev-good-") && name.ends_with(&format!("Z-{id}.png")),
        "{name}"
    );
    assert!(line.starts_with("INFO ") && line.ends_with(&files[0].display().to_string()));
    let (width, height, depth, color, pixels) = read_png(&files[0]);
    assert_eq!((width, height), (u32::from(WIDTH), u32::from(HEIGHT)));
    assert_eq!(
        (depth, color),
        (png::BitDepth::Four, png::ColorType::Grayscale)
    );
    assert_eq!(pixels, frame());

    // A second request is a second capture, with a new id.
    request(&dir);
    assert_ne!(asked(&mut ws).await, id);
}

#[tokio::test(start_paused = true)]
async fn a_capture_that_does_not_add_up_is_not_saved() {
    for (name, how, reason) in [
        ("dev-hash", Answer::BadHash, "the totals do not match"),
        ("dev-short", Answer::Short, "only"),
        ("dev-failed", Answer::Failed, "no memory"),
        ("dev-dropped", Answer::Dropped, "the connection ended"),
    ] {
        let dir = dir(name);
        let mut ws = connect(name, Some(&dir)).await;
        request(&dir);
        let id = asked(&mut ws).await;
        answer(&mut ws, id, how).await;
        let line = logged(name, "failed").await;
        assert!(
            line.contains(&format!("capture: {name} failed: ")),
            "{line}"
        );
        assert!(line.contains(reason), "{line}");
        assert!(saved(&dir).is_empty(), "{name} left a file");
    }
}

#[tokio::test(start_paused = true)]
async fn a_request_while_one_is_in_flight_is_ignored() {
    let dir = dir("busy");
    let mut ws = connect("dev-busy", Some(&dir)).await;
    request(&dir);
    asked(&mut ws).await;
    request(&dir);
    logged("dev-busy", "busy").await;
    assert!(!dir.join("capture-request").exists());
}

#[tokio::test(start_paused = true)]
async fn without_a_captures_directory_nothing_is_asked() {
    let mut ws = connect("dev-none", None).await;
    let waited = tokio::time::timeout(Duration::from_secs(30), asked(&mut ws)).await;
    assert!(waited.is_err());
}

#[tokio::test(start_paused = true)]
async fn an_unanswered_request_times_out_and_the_next_is_sent() {
    let dir = dir("silent");
    let mut ws = connect("dev-silent", Some(&dir)).await;
    request(&dir);
    let first = asked(&mut ws).await;
    let line = logged("dev-silent", "failed").await;
    assert!(
        line.starts_with("WARN ") && line.ends_with("failed: no answer"),
        "{line}"
    );
    request(&dir);
    assert_ne!(asked(&mut ws).await, first);
}

#[tokio::test(start_paused = true)]
async fn a_capture_that_stops_midway_times_out() {
    let dir = dir("stalled");
    let mut ws = connect("dev-stalled", Some(&dir)).await;
    request(&dir);
    let id = asked(&mut ws).await;
    let begin = protocol::Part::Begin {
        width: WIDTH,
        height: HEIGHT,
        bytes: frame().len() as u32,
    };
    say(&mut ws, id, begin).await;
    logged("dev-stalled", "stopped answering").await;
}

#[tokio::test(start_paused = true)]
async fn two_captures_in_a_row_are_two_files() {
    let dir = dir("twice");
    let mut ws = connect("dev-twice", Some(&dir)).await;
    for _ in 0..2 {
        request(&dir);
        let id = asked(&mut ws).await;
        answer(&mut ws, id, Answer::Good).await;
        // Each save logs once; wait for the count to reach the files wanted.
        while saved(&dir).len() < 1 + usize::from(id > 1) {
            sleep(Duration::from_millis(100)).await;
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    assert_eq!(saved(&dir).len(), 2);
}

#[test]
fn a_same_second_same_name_capture_does_not_replace_a_file() {
    let dir = dir("names");
    fs::write(dir.join("a.png"), b"first").unwrap();
    let (path, _) = addon::capture::create(&dir, "a").unwrap();
    assert_eq!(path, dir.join("a-1.png"));
    assert_eq!(fs::read(dir.join("a.png")).unwrap(), b"first");
}

#[tokio::test(start_paused = true)]
async fn a_directory_named_like_the_request_file_is_not_a_request() {
    let dir = dir("directory");
    fs::create_dir(dir.join("capture-request")).unwrap();
    let mut ws = connect("dev-directory", Some(&dir)).await;
    let waited = tokio::time::timeout(Duration::from_secs(30), asked(&mut ws)).await;
    assert!(waited.is_err());
    assert!(dir.join("capture-request").is_dir());
    assert!(lines("dev-directory").is_empty());
}

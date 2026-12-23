//! What a photo read logs: the sizes of the picture at debug, and no address, recipe or
//! picture in any line.
//!
//! This binary holds one test: the logger is global.

use std::sync::Mutex;

use addon::actions::{Actions, Running};
use addon::photo::{self, MealieUrl, ZONE};
use protocol::cooking::RecipeId;
use protocol::{Act, Action};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Capture;

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        if record.target().starts_with("addon") {
            let line = format!("{} {}", record.level(), record.args());
            LINES.lock().unwrap().push(line);
        }
    }

    fn flush(&self) {}
}

#[tokio::test]
async fn a_photo_logs_its_sizes_at_debug_and_nothing_that_identifies_it() {
    log::set_logger(&Capture).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    let picture = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/picture.webp"
    ))
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let body = picture.clone();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut head = [0; 1024];
        let _ = socket.read(&mut head).await.unwrap();
        let mut reply =
            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
        reply.extend_from_slice(&body);
        socket.write_all(&reply).await.unwrap();
    });
    let url = MealieUrl::parse(&format!("http://127.0.0.1:{port}")).unwrap();
    let actions = photo::reads(Actions::new(false), url);
    let mut running = Running::new(&actions, "inkdash-a1b2c3");
    let action = Action::Photo {
        id: RecipeId([0xAB; 16]),
        rev: 0,
    };
    assert!(running.start(Act { seq: 1, action }).is_none());
    running.next().await;

    let prepared = photo::prepare(&picture, ZONE).unwrap();
    let lines = LINES.lock().unwrap();
    let sizes = format!(
        "DEBUG photo: {} bytes fetched, {} packed, {} compressed",
        picture.len(),
        prepared.packed,
        prepared.pixels.len()
    );
    assert!(lines.contains(&sizes), "{lines:?}");
    for line in lines.iter() {
        assert!(
            !line.contains("abababab") && !line.contains(&port.to_string()),
            "{line}"
        );
    }
}

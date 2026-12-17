//! The server's talk loop with a test device that sends log lines: they reach the add-on's log
//! in order at their own levels, and the device is told what is kept.
//!
//! This binary holds one test: the logger is global.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use addon::server::{Encoded, Server, Timing, token_matches};
use futures_util::{SinkExt, StreamExt};
use protocol::{
    CURRENT, Context, FromDevice, Hello, Log, Logged, Read, Secret, TimeZone, ToDevice, UtcMillis,
    decode, encode,
};
use tokio::io::duplex;
use tokio::sync::watch;
use tokio_tungstenite::client_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::http::Request;

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
const TIMING: Timing = Timing {
    heartbeat_every: Duration::from_secs(3600),
    quiet_limit: Duration::from_secs(3600),
    upgrade_within: Duration::from_secs(10),
};

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Capture;

impl log::Log for Capture {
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

fn records(lines: &[(u8, &[u8])]) -> Vec<u8> {
    lines
        .iter()
        .flat_map(|(level, text)| [&[*level, text.len() as u8][..], text].concat())
        .collect()
}

#[tokio::test]
async fn a_devices_lines_are_logged_in_order_and_acknowledged() {
    log::set_logger(&Capture).unwrap();
    log::set_max_level(log::LevelFilter::Info);

    let (_states, rx) = watch::channel::<Encoded>(None);
    let context = || {
        Some(Context {
            now: UtcMillis(0),
            tz: TimeZone {
                offset_min: 0,
                next: None,
            },
        })
    };
    let allow = |_: &Hello, token: &Secret| token_matches(&Secret::new(TOKEN), token);
    let server = Arc::new(Server::new(allow, rx, context, TIMING));

    let (near, far) = duplex(64 * 1024);
    tokio::spawn(async move { server.handle(far).await });
    let hello = Hello {
        protocol: CURRENT,
        device: "inkdash-a1b2c3".into(),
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
    let (mut ws, _) = client_async(request.body(()).unwrap(), near).await.unwrap();

    let mut send = async |first: u32, lines: &[(u8, &[u8])]| -> Logged {
        let bytes = records(lines);
        let log = FromDevice::Log(Log {
            store: 5,
            boot: 3,
            first,
            lost: 0,
            lines: &bytes,
        });
        ws.send(Message::Binary(encode(&log).into())).await.unwrap();
        loop {
            let Message::Binary(reply) = ws.next().await.unwrap().unwrap() else {
                continue;
            };
            match decode::<ToDevice>(&reply) {
                Ok(Read::Message(ToDevice::Logged(logged))) => return logged,
                _ => continue,
            }
        }
    };

    let logged = send(0, &[(3, b"up"), (1, b"failed"), (2, b"odd \xff")]).await;
    assert_eq!(logged, Logged { store: 5, next: 3 });
    // The same batch again, then one that overlaps it by a line.
    let logged = send(0, &[(3, b"up"), (1, b"failed"), (2, b"odd \xff")]).await;
    assert_eq!(logged, Logged { store: 5, next: 3 });
    let logged = send(2, &[(2, b"odd \xff"), (3, b"next")]).await;
    assert_eq!(logged, Logged { store: 5, next: 4 });

    let lines = LINES.lock().unwrap().clone();
    let from_device: Vec<&str> = lines
        .iter()
        .filter(|l| l.contains(" | "))
        .map(String::as_str)
        .collect();
    assert_eq!(
        from_device,
        [
            "INFO inkdash-a1b2c3 #3 | up",
            "ERROR inkdash-a1b2c3 #3 | failed",
            "WARN inkdash-a1b2c3 #3 | odd \u{fffd}",
            "INFO inkdash-a1b2c3 #3 | next",
        ]
    );
}

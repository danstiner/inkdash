//! The two ends name their builds to each other: the device's firmware in the add-on's log, the
//! add-on's build on the device's link.

use std::sync::mpsc::channel;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use addon::server::{Timing, VERSION, token_matches};
use link::{Change, Link};
use protocol::{Build, Context, Hello, Secret, TimeZone, UtcMillis};
use tokio::sync::watch;

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
const FIRMWARE: &str = "9.8.7+abcdef0";

static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Capture;

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        if record.level() <= log::Level::Info {
            LOG.lock().unwrap().push(record.args().to_string());
        }
    }

    fn flush(&self) {}
}

fn capture() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        log::set_logger(&Capture).unwrap();
        log::set_max_level(log::LevelFilter::Info);
    });
}

#[tokio::test]
async fn each_end_learns_the_others_build() {
    capture();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (_states, rx) = watch::channel(None);
    let timing = Timing {
        heartbeat_every: Duration::from_millis(50),
        quiet_limit: Duration::from_secs(5),
        upgrade_within: Duration::from_secs(5),
    };
    let allow = |_: &Hello, token: &Secret| token_matches(&Secret::new(TOKEN), token);
    let serving = tokio::spawn(addon::server::serve(
        listener,
        allow,
        rx,
        || Context {
            now: UtcMillis(0),
            tz: TimeZone {
                offset_s: 0,
                next: None,
            },
        },
        timing,
        None,
    ));

    let (tx, builds) = channel();
    std::thread::spawn(move || {
        let settings = link::Settings {
            host: addr.ip().to_string(),
            port: addr.port(),
            token: Secret::new(TOKEN),
            pin: None,
            device: "a1b2c3".into(),
            firmware: FIRMWARE.into(),
        };
        let timing = link::Timing::default();
        let stream = link::plain(&settings, &timing).unwrap();
        let mut sink = |change: Change, link: &Link| {
            if change == Change::Connected {
                let _ = tx.send(link.addon());
            }
        };
        link::session(
            stream,
            &settings,
            &timing,
            None,
            &mut || None,
            &mut link::Idle,
            &mut link::Feed::off(),
            &mut link::CaptureFeed::off(),
            &mut Link::new(1024),
            &mut sink,
        );
    });
    let heard = tokio::task::spawn_blocking(move || builds.recv_timeout(Duration::from_secs(5)))
        .await
        .unwrap()
        .unwrap();
    serving.abort();

    assert_eq!(heard, Build::new(VERSION).0);
    assert!(
        VERSION.starts_with(env!("CARGO_PKG_VERSION")) && VERSION.len() <= protocol::BUILD_MAX,
        "{VERSION}"
    );
    let lines = LOG.lock().unwrap().clone();
    let want = format!("server: a1b2c3 connected, firmware {FIRMWARE}");
    assert!(lines.contains(&want), "{lines:?}");
}

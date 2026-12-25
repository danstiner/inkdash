//! The real server against the real link client: a device's report is logged at info, never
//! with the token or the address.
//!
//! This binary holds one test: the logger is global.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use addon::server::{Encoded, Timing, serve};
use link::Link;
use link::report::{Boot, Facts, Running, report};
use protocol::{Context, Held, Id, Secret, Tag, TimeZone, Using, UtcMillis};
use tokio::net::TcpListener;
use tokio::sync::watch;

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

fn lines() -> Vec<String> {
    LINES.lock().unwrap().clone()
}

#[tokio::test]
async fn a_devices_report_is_logged_at_info() {
    log::set_logger(&Capture).unwrap();
    log::set_max_level(log::LevelFilter::Info);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (_states, rx) = watch::channel::<Encoded>(None);
    tokio::spawn(serve(
        listener,
        |_, token| addon::server::token_matches(&Secret::new(TOKEN), token),
        rx,
        || Context {
            now: UtcMillis(0),
            tz: TimeZone {
                offset_s: 0,
                next: None,
            },
        },
        TIMING,
        None,
        Default::default(),
    ));

    let sha: [u8; 32] = std::array::from_fn(|i| i as u8 + 1);
    let facts = Facts {
        running: Running::new("ota_0", Boot::Unverified, &sha).unwrap(),
        locale: Held::Header {
            format: 1,
            tag: Tag::new("en").unwrap(),
            id: Id::new([0xaa; 16]),
        },
        using: Using::Pack,
        battery: Some(battery::Battery {
            percent: Some(70),
            charger: Some(battery::Charger {
                charging: false,
                full: false,
                power_good: false,
            }),
        }),
    };
    let device = report(&facts);
    // The client reads in real time on its own thread, as on the device.
    std::thread::spawn(move || {
        let settings = link::Settings {
            host: "127.0.0.1".into(),
            port,
            token: Secret::new(TOKEN),
            pin: None,
            device: "inkdash-a1b2c3".into(),
            firmware: "0.4.0".into(),
        };
        let timing = link::Timing::default();
        let stream = link::plain(&settings, &timing).unwrap();
        link::session(
            stream,
            &settings,
            &timing,
            Some(device),
            &mut || None,
            &mut link::Idle,
            &mut link::Feed::off(),
            &mut Link::new(1024),
            &mut |_, _| {},
        );
    });

    let want = "INFO device inkdash-a1b2c3: firmware 0.4.0, app 0102030405060708 on ota_0, \
                pending; locale en format 1 aaaaaaaaaaaaaaaa, in use, \
                battery 70 %";
    let deadline = Instant::now() + Duration::from_secs(10);
    while !lines().iter().any(|l| l == want) {
        assert!(Instant::now() < deadline, "no report line in {:?}", lines());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    for line in lines() {
        assert!(
            !line.contains(TOKEN) && !line.contains("127.0.0.1"),
            "{line}"
        );
    }
}

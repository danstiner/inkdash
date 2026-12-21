//! A device's request to read its calendars now, with the fake Home Assistant, the add-on's
//! tasks and a device's link client in one process.
//!
//! The client reads in real time on its own thread; waiting on it in `spawn_blocking` keeps the
//! paused clock from running ahead.

mod fake_ha;
mod fixtures;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use addon::app::{self, Parts, Source};
use addon::server::Timing;
use addon::widgets::{CalendarWidget, Widgets};
use fake_ha::{Behaviour::Serve, Fake};
use jiff::Timestamp;
use link::{Change, Link};
use protocol::{Secret, Widget, overview};
use tokio::net::TcpListener;
use tokio::time::{Instant, advance, pause};

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
const FAMILY: &str = "calendar.family";
const WORK: &str = "calendar.work";
// Long enough that the paused clock's jumps never close the connection.
const TIMING: Timing = Timing {
    heartbeat_every: Duration::from_secs(3600),
    quiet_limit: Duration::from_secs(30 * 24 * 3600),
    upgrade_within: Duration::from_secs(10),
};
/// 11:30 in Berlin, on 2026-12-17.
const START: &str = "2026-12-17T10:30:00Z";
const REAL_WAIT: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_millis(300);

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

/// What the device's calendar widget holds: the events on each day.
type Counts = [u16; 4];

struct Rig {
    fake: Fake,
    /// Set to make the device ask for a refresh.
    refresh: Arc<AtomicBool>,
    states: Arc<Mutex<Receiver<Counts>>>,
}

impl Rig {
    /// The next state's counts, or none when none comes within `wait`.
    async fn next(&self, wait: Duration) -> Option<Counts> {
        let states = self.states.clone();
        tokio::task::spawn_blocking(move || states.lock().unwrap().recv_timeout(wait).ok())
            .await
            .unwrap()
    }

    async fn state(&self) -> Counts {
        self.next(REAL_WAIT).await.expect("no state came")
    }

    /// The device asks for the calendars to be read now, as it does on opening the page.
    fn ask(&self) {
        self.refresh.store(true, Ordering::Release);
    }

    /// How many calendar subscriptions the fake has seen.
    fn subscriptions(&self) -> usize {
        let seen = self.fake.seen.lock().unwrap();
        seen.iter()
            .filter(|m| m["type"] == "calendar/event/subscribe")
            .count()
    }
}

async fn rig() -> Rig {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        log::set_logger(&Capture).unwrap();
        log::set_max_level(log::LevelFilter::Trace);
    });
    let fake = Fake::start(vec![Serve]).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let widgets = Widgets {
        calendars: vec![CalendarWidget {
            slot: overview::MIDDLE_1,
            calendars: vec![FAMILY.into(), WORK.into()],
        }],
        ..Widgets::default()
    };
    let begun = Instant::now();
    let start: Timestamp = START.parse().unwrap();
    tokio::spawn(app::run(Parts {
        listener,
        token: Secret::new(TOKEN),
        home: Source::HomeAssistant {
            url: fake.url.clone(),
            token: Secret::new("invented-supervisor"),
            widgets,
        },
        now: move || start + begun.elapsed(),
        timing: TIMING,
        offering: None,
    }));
    let (tx, rx) = channel();
    let refresh = Arc::new(AtomicBool::new(false));
    let asked = refresh.clone();
    std::thread::spawn(move || {
        let settings = link::Settings {
            host: addr.ip().to_string(),
            port: addr.port(),
            token: Secret::new(TOKEN),
            pin: None,
            device: "test".into(),
            firmware: "0.0.0".into(),
        };
        // A short read, so a request leaves within it.
        let timing = link::Timing {
            read: Duration::from_millis(20),
            ..link::Timing::default()
        };
        let stream = link::plain(&settings, &timing).unwrap();
        let mut sink = |change: Change, link: &Link| {
            if change != Change::State {
                return;
            }
            for slot in link.state().unwrap().slots.iter() {
                if let Widget::Calendar(calendar) = slot.widget {
                    let _ = tx.send(calendar.event_counts);
                }
            }
        };
        link::session(
            stream,
            &settings,
            &timing,
            None,
            &mut || None,
            &mut || asked.swap(false, Ordering::AcqRel),
            &mut link::Idle,
            &mut link::Feed::off(),
            &mut Link::new(8 * 1024),
            &mut sink,
        );
    });
    Rig {
        fake,
        refresh,
        states: Arc::new(Mutex::new(rx)),
    }
}

#[tokio::test]
async fn a_refresh_request_reads_the_calendars_now_and_sends_only_a_changed_state() {
    let rig = rig().await;
    rig.state().await;
    pause();
    let before = rig.subscriptions();

    // Nothing changed: both calendars are read again and no state goes.
    rig.ask();
    assert!(rig.next(QUIET).await.is_none());
    assert_eq!(rig.subscriptions(), before + 2);

    // A change at Home Assistant that no event told of, read at the next request.
    advance(Duration::from_secs(61)).await;
    rig.fake.set_calendar(FAMILY, "calendar_changed");
    rig.ask();
    assert_eq!(rig.state().await, [1, 1, 1, 0]);
    assert_eq!(rig.subscriptions(), before + 4);

    // A second request within the minute is skipped, with a debug line.
    rig.fake.set_calendar(FAMILY, "calendar_second");
    rig.ask();
    assert!(rig.next(QUIET).await.is_none());
    assert_eq!(rig.subscriptions(), before + 4);
    let lines = LINES.lock().unwrap().clone();
    let skipped = "DEBUG server: test asked for a refresh again, skipped";
    assert_eq!(lines.iter().filter(|l| *l == skipped).count(), 1);
    assert!(
        lines
            .iter()
            .all(|l| !l.contains("refresh") || l.starts_with("DEBUG"))
    );

    // After the minute it is read.
    advance(Duration::from_secs(61)).await;
    rig.ask();
    assert_eq!(rig.state().await, [1, 2, 0, 0]);
}

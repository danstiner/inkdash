//! What the calendar lane logs: counts, never a title or an entity id.
//!
//! This binary holds one test: the logger is global.

mod fake_ha;
mod fixtures;

use std::sync::Mutex;
use std::time::Duration;

use addon::ha::calendar::{Answer, Answers};
use addon::ha::{Calendars, run};
use fake_ha::{Behaviour::Serve, Fake};
use jiff::{SignedDuration, Timestamp};
use protocol::Secret;
use tokio::sync::watch;
use tokio::time::{Instant, sleep};

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
const ENTITIES: [&str; 4] = [
    "calendar.family",
    "calendar.work",
    "calendar.garden",
    "calendar.gone",
];

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Capture;

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    /// Only this crate's lines: the WebSocket library's trace lines hold whole frames, and a
    /// release build does not emit them.
    fn log(&self, record: &log::Record) {
        if record.target().starts_with("addon") {
            let line = format!("{} {}", record.level(), record.args());
            LINES.lock().unwrap().push(line);
        }
    }

    fn flush(&self) {}
}

#[tokio::test]
async fn no_line_holds_a_title_or_an_entity_id() {
    log::set_logger(&Capture).unwrap();
    log::set_max_level(log::LevelFilter::Trace);

    let fake = Fake::start(vec![Serve]).await;
    fake.set_calendar("calendar.work", "calendar_null");
    fake.set_calendar("calendar.garden", "calendar_odd");
    fake.set_calendar("calendar.gone", "calendar_not_found");
    let (home, _home_rx) = watch::channel(Default::default());
    let (states, _) = watch::channel(Default::default());
    let (out, mut answers) = watch::channel(Answers::new());
    // Two seconds before midnight in Berlin, so the day turns while the test runs.
    let start: Timestamp = "2026-12-17T22:59:58Z".parse().unwrap();
    let began = Instant::now();
    let calendars = Calendars {
        entities: ENTITIES.iter().map(|e| e.to_string()).collect(),
        out,
        retry_first: Duration::from_millis(200),
        wall: Box::new(move || start + SignedDuration::try_from(began.elapsed()).unwrap()),
        refresh: watch::channel(()).1,
    };
    let url = fake.url.clone();
    tokio::spawn(async move {
        run(
            &url,
            Secret::new(TOKEN),
            home,
            states,
            Vec::new(),
            None,
            Some(calendars),
            None,
            addon::ha::call::channel().1,
        )
        .await
    });
    // Each calendar answers, and the day turns: the family calendar's events come twice.
    let wait = answers.wait_for(|a| a.len() == 4);
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .unwrap()
        .unwrap();
    sleep(Duration::from_secs(4)).await;
    fake.push_calendar("calendar.family", "calendar_changed");
    sleep(Duration::from_millis(300)).await;
    assert!(matches!(
        answers.borrow()["calendar.family"],
        Answer::Events(_)
    ));

    let lines = LINES.lock().unwrap().clone();
    for want in [
        "calendars: 4 followed, 3 failed",
        "a new day, 4 subscriptions made again",
        "refused a calendar subscription (not_found)",
        "neither a list nor null",
    ] {
        assert!(
            lines.iter().any(|l| l.contains(want)),
            "{want} in {lines:#?}"
        );
    }
    for line in &lines {
        for secret in [
            "calendar.",
            "Invented",
            "family",
            "Europe/Berlin",
            "Example",
        ] {
            assert!(!line.contains(secret), "{secret} in {line}");
        }
    }
}

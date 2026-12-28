//! What the weather entity's report reads log: trace lines that never hold the entity id.
//!
//! This binary holds one test: the logger is global.

mod fake_ha;
mod fixtures;

use std::sync::Mutex;
use std::time::Duration;

use addon::ha::session::REPORTED_POLL_EVERY;
use addon::ha::states::States;
use addon::ha::{Weather, run};
use fake_ha::{Behaviour::Serve, Fake};
use protocol::{Secret, UtcMillis};
use tokio::sync::watch;
use tokio::time::{advance, pause};

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
const ENTITY: &str = "weather.example";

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

/// Lets the add-on and the fake answer in real time.
async fn settle() {
    tokio::task::spawn_blocking(|| std::thread::sleep(Duration::from_millis(300)))
        .await
        .unwrap();
}

#[tokio::test]
async fn no_line_about_the_reports_holds_the_entity_id() {
    log::set_logger(&Capture).unwrap();
    log::set_max_level(log::LevelFilter::Trace);

    let fake = Fake::start(vec![Serve]).await;
    fake.set_entities("weather-added");
    let (home, _home_rx) = watch::channel(Default::default());
    let (states, mut states_rx) = watch::channel(States::default());
    let (out, _forecast) = watch::channel(None);
    let weather = Weather {
        entity: ENTITY.into(),
        out,
        hours: watch::channel(None).0,
        retry_first: Duration::from_secs(1),
    };
    let url = fake.url.clone();
    tokio::spawn(async move {
        run(
            &url,
            Secret::new(TOKEN),
            home,
            states,
            Vec::new(),
            Some(weather),
            None,
            None,
            addon::ha::call::channel().1,
        )
        .await
    });
    let wait = states_rx.wait_for(|s| s.get(ENTITY).is_some());
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .unwrap()
        .unwrap();
    settle().await;
    pause();

    // A failed render, then a report, then a refusal.
    advance(REPORTED_POLL_EVERY + Duration::from_secs(1)).await;
    settle().await;
    assert_eq!(states_rx.borrow().get(ENTITY).unwrap().last_reported, None);
    fake.set_reported("2026-12-12T14:40:00.250Z");
    advance(REPORTED_POLL_EVERY + Duration::from_secs(1)).await;
    settle().await;
    let reported = states_rx.borrow().get(ENTITY).unwrap().last_reported;
    assert_eq!(reported, Some(UtcMillis(1_797_086_400_250)));
    fake.refuse_templates(true);
    advance(REPORTED_POLL_EVERY + Duration::from_secs(1)).await;
    settle().await;

    let lines = LINES.lock().unwrap().clone();
    for want in [
        "TRACE the template rendered no last_reported for the weather entity",
        "TRACE the weather entity's last report was read",
        "TRACE Home Assistant refused the template (unknown_command)",
    ] {
        assert!(lines.iter().any(|l| l == want), "{want} in {lines:#?}");
    }
    assert_eq!(fake.connects.lock().unwrap().len(), 1);
    for line in &lines {
        for secret in [ENTITY, "weather.", "example"] {
            assert!(!line.contains(secret), "{secret} in {line}");
        }
    }
}

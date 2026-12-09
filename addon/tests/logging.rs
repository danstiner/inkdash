mod fake_ha;
mod fixtures;

use std::sync::Mutex;

use addon::ha::{House, run};
use addon::logging;
use fake_ha::{Behaviour::Serve, Fake};
use protocol::Secret;
use tokio::sync::watch;

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";

/// What every record was, and what the add-on's filter let through.
static TARGETS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static PRINTED: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Capture;

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        TARGETS.lock().unwrap().push(record.target().into());
        if logging::allowed(record.metadata()) {
            let line = format!("{}: {}", record.level(), record.args());
            PRINTED
                .lock()
                .unwrap()
                .push(format!("{}: {line}", record.target()));
        }
    }
    fn flush(&self) {}
}

fn meta(target: &str) -> log::Metadata<'_> {
    log::Metadata::builder().target(target).build()
}

#[test]
fn only_the_add_ons_own_targets_are_allowed() {
    for target in ["addon", "addon::ha", "addon::ha::session"] {
        assert!(logging::allowed(&meta(target)), "{target}");
    }
    for target in [
        "addons",
        "addon_x",
        "tokio_tungstenite",
        "tungstenite::protocol",
        "",
    ] {
        assert!(!logging::allowed(&meta(target)), "{target}");
    }
}

#[tokio::test]
async fn the_token_is_in_no_log_line_even_at_trace() {
    log::set_logger(&Capture).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    let fake = Fake::start(vec![Serve]).await;
    let (tx, mut house) = watch::channel(House::default());
    let url = fake.url.clone();
    tokio::spawn(async move { run(&url, Secret::new(TOKEN), tx).await });
    house.wait_for(|h| h.time_zone.is_some()).await.unwrap();

    let targets = TARGETS.lock().unwrap();
    assert!(
        targets.iter().any(|t| t.contains("tungstenite")),
        "the library logged nothing to filter"
    );
    let printed = PRINTED.lock().unwrap();
    assert!(!printed.is_empty());
    assert!(
        printed.iter().all(|l| !l.contains(TOKEN)),
        "a printed line holds the token"
    );
    assert!(
        printed.iter().all(|l| !l.contains("tungstenite")),
        "a library line got through"
    );
}

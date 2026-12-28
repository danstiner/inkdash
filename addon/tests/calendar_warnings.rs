//! How often the calendar lane warns: once for a cause, per calendar, then at trace.
//!
//! This binary holds one test: the logger is global.

mod fake_ha;
mod fixtures;

use std::sync::Mutex;
use std::time::Duration;

use addon::ha::calendar::{Answer, Answers};
use addon::ha::{Calendars, run};
use fake_ha::{Behaviour, Fake};
use jiff::{SignedDuration, Timestamp};
use protocol::Secret;
use tokio::sync::watch;
use tokio::time::{Instant, sleep};

const TOKEN: &str = "invented-token-0123456789abcdef0123456789";
const FAMILY: &str = "calendar.family";
const WORK: &str = "calendar.work";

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

/// How many lines so far start with `level` and hold `text`.
fn count(level: &str, text: &str) -> usize {
    let lines = LINES.lock().unwrap();
    let said = lines.iter();
    said.filter(|l| l.starts_with(level) && l.contains(text))
        .count()
}

/// Waits, in real time, until `ok` holds.
async fn until(what: &str, ok: impl Fn() -> bool) {
    for _ in 0..1000 {
        if ok() {
            return;
        }
        sleep(Duration::from_millis(10)).await;
    }
    panic!("{what} never came: {:#?}", LINES.lock().unwrap());
}

fn follow(fake: &Fake, entities: &[&str]) -> watch::Receiver<Answers> {
    let (home, _) = watch::channel(Default::default());
    let (states, _) = watch::channel(Default::default());
    let (out, answers) = watch::channel(Answers::new());
    let start: Timestamp = "2026-12-17T10:30:00Z".parse().unwrap();
    let began = Instant::now();
    let calendars = Calendars {
        entities: entities.iter().map(|e| e.to_string()).collect(),
        out,
        retry_first: Duration::from_millis(100),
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
    answers
}

#[tokio::test]
async fn a_cause_is_warned_of_once_for_each_calendar() {
    log::set_logger(&Capture).unwrap();
    log::set_max_level(log::LevelFilter::Trace);

    // One calendar refused again and again while the other answers lists: one warning. The
    // connection is lost half a second in, and the refusal after it warns again.
    let refused = "refused a calendar subscription (not_found)";
    let again = "refused a calendar subscription again (not_found)";
    let fake = Fake::start(vec![Behaviour::Lose, Behaviour::Serve]).await;
    fake.set_calendar(FAMILY, "calendar_not_found");
    let mut answers = follow(&fake, &[FAMILY, WORK]);
    until("trace repeats", || count("TRACE", again) >= 2).await;
    assert_eq!(count("WARN", refused), 1);
    until("the warning after the reconnect", || {
        count("WARN", refused) == 2
    })
    .await;
    sleep(Duration::from_millis(500)).await;
    assert_eq!(count("WARN", refused), 2);
    assert_eq!(fake.connects.lock().unwrap().len(), 2);

    // An odd answer is warned of once for the calendar, until it gives a valid one.
    let odd = "neither a list nor null";
    let before = count("WARN", odd);
    fake.set_calendar(FAMILY, "calendar_events");
    let wait = answers.wait_for(|a| matches!(a.get(FAMILY), Some(Answer::Events(_))));
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .unwrap()
        .unwrap();
    fake.push_calendar(WORK, "calendar_odd");
    fake.push_calendar(WORK, "calendar_odd");
    until("the repeat at trace", || {
        count("TRACE", "again neither") == 1
    })
    .await;
    assert_eq!(count("WARN", odd), before + 1);
    fake.push_calendar(WORK, "calendar_changed");
    sleep(Duration::from_millis(200)).await;
    fake.push_calendar(WORK, "calendar_odd");
    until("a second warning", || count("WARN", odd) == before + 2).await;

    // A zone that cannot be read, with none set: every calendar is failed, and warned of once.
    let fake = Fake::start(vec![Behaviour::Serve]).await;
    fake.set_time_zone("Nowhere/Invented");
    let mut answers = follow(&fake, &[FAMILY, WORK]);
    let wait = answers.wait_for(|a| a.len() == 2 && a.values().all(|v| *v == Answer::Failed));
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .unwrap()
        .unwrap();
    assert!(
        fake.seen_types()
            .iter()
            .all(|t| t != "calendar/event/subscribe")
    );
    let zone = "the time zone is not in the tz database";
    fake.push_config_change();
    until("the repeat at trace", || {
        count("TRACE", "again not in the tz database") == 1
    })
    .await;
    assert_eq!(count("WARN", zone), 1);
    // A zone that can be read is subscribed as normal.
    fake.set_time_zone("Europe/Berlin");
    fake.push_config_change();
    let wait = answers.wait_for(|a| a.values().all(|v| matches!(v, Answer::Events(_))));
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .unwrap()
        .unwrap();
}

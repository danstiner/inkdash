//! What a shaping of the calendars logs: once, over the calendars followed, however many widgets
//! show them, and never a title or an entity ID.
//!
//! This binary holds one test: the logger is global.

use std::sync::Mutex;
use std::time::Duration;

use addon::calendar::DAY_EVENTS;
use addon::ha::Home;
use addon::ha::calendar::{Answer, Answers};
use addon::home::{CalendarSource, Sources, run};
use addon::widgets::CalendarWidget;
use jiff::Timestamp;
use protocol::overview;
use serde_json::json;
use tokio::sync::watch;
use tokio::time::{Instant, sleep};

const FAMILY: &str = "calendar.family";
const WORK: &str = "calendar.work";
const WINDOW: &str = "2026-12-17T00:00:00+01:00";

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

fn widget(slot: protocol::SlotId, calendars: &[&str]) -> CalendarWidget {
    CalendarWidget {
        slot,
        calendars: calendars.iter().map(|c| c.to_string()).collect(),
    }
}

#[tokio::test(start_paused = true)]
async fn a_calendar_two_widgets_show_is_one_problem() {
    log::set_logger(&Capture).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    // The family calendar has one event that cannot be read and a day with two events more than
    // a day takes; the work calendar failed. Each is in both widgets: the failed calendar and the
    // unusable event count once, and the two events left out count in each widget.
    let unusable = json!({"start": "not a time", "summary": "Invented", "all_day": false});
    let mut events = vec![unusable];
    for i in 0..DAY_EVENTS + 2 {
        events.push(json!({
            "start": "2026-12-17T09:00:00+01:00",
            "end": "2026-12-17T10:00:00+01:00",
            "summary": format!("Invented {i}"),
            "all_day": false,
        }));
    }
    let mut answers = Answers::new();
    answers.ask(WINDOW);
    answers.insert(FAMILY.into(), Answer::read(Some(&json!(events))).unwrap());
    answers.insert(WORK.into(), Answer::Failed);
    let widgets = vec![
        widget(overview::MIDDLE_1, &[FAMILY, WORK]),
        widget(overview::BOTTOM_2, &[WORK, FAMILY]),
    ];
    let (_answers, answers) = watch::channel(answers);
    let (_home, home) = watch::channel(Home {
        connected: true,
        time_zone: Some("Europe/Berlin".into()),
        ..Home::default()
    });
    let (zone, _) = watch::channel(jiff::tz::TimeZone::UTC);
    let (state, _) = watch::channel(None);
    let (begun, start) = (
        Instant::now(),
        "2026-12-17T10:30:00Z".parse::<Timestamp>().unwrap(),
    );
    let widgets = Sources {
        clock: true,
        weather: None,
        calendars: Some(CalendarSource { widgets, answers }),
        fixed: Vec::new(),
    };
    let task = tokio::spawn(run(home, zone, state, widgets, move || {
        start + begun.elapsed()
    }));
    sleep(Duration::from_secs(5)).await;
    task.abort();
    let lines = LINES.lock().unwrap().clone();
    let said: Vec<_> = lines
        .iter()
        .filter(|l| l.contains("calendars failed"))
        .collect();
    assert_eq!(
        said,
        ["WARN calendar: 1 calendars failed, 1 events unusable, 4 left out"],
        "{lines:#?}"
    );
    for line in &lines {
        for secret in ["calendar.", "Invented", "family", "Europe/Berlin"] {
            assert!(!line.contains(secret), "{secret} in {line}");
        }
    }
}
